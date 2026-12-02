import { useQuery, useQueryClient } from '@tanstack/react-query'
import { ArrowLeft, Check, Lock, TriangleAlert } from 'lucide-react'
import { useCallback, useEffect, useRef, useState } from 'react'
import { useNavigate, useParams } from 'react-router-dom'
import { Dialog } from '@/components/dialog'
import { Badge, Button, ErrorNote, Spinner } from '@/components/ui'
import { api, ApiError } from '@/lib/api'
import { editUrl, type OpenedDoc } from '@/lib/docs'
import { filesUrl, parentPath } from '@/lib/files'
import { toast } from '@/lib/store'
import { DocSurface, EditorToolbar, useDocEditor } from './DocEditor'

type Saved = { path: string; name: string; etag: string; copy: boolean }

export default function EditorPage() {
  const splat = useParams()['*'] ?? ''
  const path = '/' + splat.replace(/\/+$/, '')
  const q = useQuery({
    queryKey: ['doc', path], queryFn: () => api.get<OpenedDoc>('/docs/open', { path }),
    staleTime: Infinity, gcTime: 0, refetchOnWindowFocus: false, refetchOnReconnect: false, retry: false,
  })
  const nav = useNavigate()
  const back = () => nav(filesUrl(parentPath(path)))
  if (q.isLoading) return <div className="flex h-full items-center justify-center"><Spinner className="h-7 w-7" /></div>
  if (q.isError || !q.data) {
    return (
      <div className="mx-auto mt-24 flex max-w-sm flex-col items-center gap-4 px-6 text-center">
        <TriangleAlert className="h-8 w-8 text-warn" aria-hidden />
        <div className="text-sm text-fg-2">{(q.error as Error | null)?.message ?? 'Could not open this document.'}</div>
        <Button onClick={back}>Back to files</Button>
      </div>
    )
  }
  return <Loaded doc={q.data} onBack={back} />
}

function Loaded({ doc, onBack }: { doc: OpenedDoc; onBack: () => void }) {
  const qc = useQueryClient()
  const nav = useNavigate()
  const [dirty, setDirty] = useState(false)
  const [saving, setSaving] = useState(false)
  const [saved, setSaved] = useState(false)
  const [etag, setEtag] = useState(doc.etag)
  const [dialog, setDialog] = useState<'lossy' | 'conflict' | null>(null)
  const [err, setErr] = useState<unknown>(null)
  const lossyOk = useRef(false)
  const plain = doc.format === 'txt'
  const editor = useDocEditor({ html: doc.html, plain, editable: doc.writable, onChange: () => { setDirty(true); setSaved(false) } })

  const save = useCallback(async (opts: { force?: boolean; copy?: boolean } = {}) => {
    if (!editor || !doc.writable) return
    if (doc.lossy && !lossyOk.current && !opts.copy) { setDialog('lossy'); return }
    setSaving(true); setErr(null); setDialog(null)
    try {
      const r = await api.put<Saved>('/docs/save', { html: editor.getHTML(), etag, ...opts }, { path: doc.path })
      void qc.invalidateQueries({ queryKey: ['files'] }); void qc.invalidateQueries({ queryKey: ['recent'] })
      if (r.copy) { setDirty(false); toast(`Saved a copy as “${r.name}”`, 'ok'); nav(editUrl(r.path), { replace: true }); return }
      setEtag(r.etag); setDirty(false); setSaved(true)
    } catch (e) {
      if (e instanceof ApiError && e.status === 409 && e.code === 'conflict') setDialog('conflict'); else setErr(e)
    } finally { setSaving(false) }
  }, [editor, doc, etag, qc, nav])

  // ⌘S / Ctrl+S, and a warning before closing the tab with unsaved work
  const saveRef = useRef(save); saveRef.current = save
  useEffect(() => {
    const k = (e: KeyboardEvent) => { if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 's') { e.preventDefault(); void saveRef.current() } }
    const b = (e: BeforeUnloadEvent) => { if (dirty) { e.preventDefault(); e.returnValue = '' } }
    addEventListener('keydown', k); addEventListener('beforeunload', b)
    return () => { removeEventListener('keydown', k); removeEventListener('beforeunload', b) }
  }, [dirty])
  useEffect(() => { document.title = `${dirty ? '• ' : ''}${doc.name} · Stash`; return () => { document.title = 'Stash' } }, [dirty, doc.name])

  const leave = () => { if (!dirty || confirm('Leave without saving your changes?')) onBack() }
  return (
    <div className="flex h-full min-h-0 flex-col">
      <header className="flex items-center gap-2 border-b border-line bg-surface px-3 py-2">
        <button aria-label="Back to files" onClick={leave} className="inline-flex h-10 w-10 items-center justify-center rounded-lg text-fg-2 hover:bg-surface-2"><ArrowLeft className="h-5 w-5" /></button>
        <div className="min-w-0 flex-1">
          <h1 className="truncate text-sm font-semibold">{doc.name}</h1>
          <div className="truncate text-xs text-muted">{parentPath(doc.path)}</div>
        </div>
        {!doc.writable && <Badge tone="warn"><Lock className="h-3 w-3" />View only</Badge>}
        {doc.writable && <span className="hidden text-xs text-muted sm:block" aria-live="polite">{saving ? 'Saving…' : dirty ? 'Unsaved changes' : saved ? <span className="inline-flex items-center gap-1 text-ok"><Check className="h-3.5 w-3.5" />Saved</span> : ''}</span>}
        {doc.writable && <Button variant="primary" loading={saving} disabled={!dirty} onClick={() => void save()}>Save</Button>}
      </header>
      {doc.lossy && (
        <div className="flex items-start gap-2 border-b border-warn/30 bg-warn-soft px-4 py-2 text-[13px] text-warn" role="status">
          <TriangleAlert className="mt-0.5 h-4 w-4 shrink-0" aria-hidden />
          <span>This {doc.format === 'docx' ? 'Word document' : 'file'} has parts the editor can’t keep: {doc.warnings.join('; ')}. {doc.writable && 'Saving will drop them, so you may prefer to save a copy.'}</span>
        </div>
      )}
      {doc.note && !doc.lossy && doc.writable && <div className="border-b border-line bg-surface-2 px-4 py-1.5 text-xs text-muted">{doc.note}</div>}
      <EditorToolbar editor={editor} plain={plain} />
      <ErrorNote error={err} />
      <DocSurface editor={editor} />

      <Dialog open={dialog === 'lossy'} onOpenChange={(b) => !b && setDialog(null)} title="Save will drop some content"
        footer={<>
          <Button variant="secondary" onClick={() => setDialog(null)}>Cancel</Button>
          <Button variant="secondary" onClick={() => void save({ copy: true })}>Save a copy</Button>
          <Button variant="danger" onClick={() => { lossyOk.current = true; void save() }}>Overwrite original</Button>
        </>}>
        <p className="text-sm text-fg-2">The editor can’t keep: {doc.warnings.join('; ')}. Overwriting replaces the original file with the simplified version. A copy leaves the original untouched.</p>
      </Dialog>
      <Dialog open={dialog === 'conflict'} onOpenChange={(b) => !b && setDialog(null)} title="This document changed"
        footer={<>
          <Button variant="secondary" onClick={() => setDialog(null)}>Keep editing</Button>
          <Button variant="secondary" onClick={() => void save({ copy: true })}>Save a copy</Button>
          <Button variant="danger" onClick={() => void save({ force: true })}>Overwrite</Button>
        </>}>
        <p className="text-sm text-fg-2">Someone (or another app) changed this file after you opened it. You can overwrite their version with yours, or save yours as a separate copy and compare.</p>
      </Dialog>
    </div>
  )
}
