import * as D from '@radix-ui/react-dialog'
import { useQuery } from '@tanstack/react-query'
import { Download, Layers, Lock, Upload, X, CheckCircle2, AlertCircle, ChevronRight, FileX2 } from 'lucide-react'
import { useCallback, useRef, useState, type FormEvent } from 'react'
import { useParams, useSearchParams } from 'react-router-dom'
import { ExtBadge, FolderGlyph } from '@/components/FileIcon'
import { Button, Empty, ErrorNote, Field, Input, Progress, Spinner } from '@/components/ui'
import { ApiError, api, urls } from '@/lib/api'
import { bytes, date, dateTime } from '@/lib/format'
import { previewable } from '@/lib/files'
import type { PublicShare } from '@/lib/types'
import { FileViewer, type PreviewSource } from '@/features/preview/viewers'
import { filesFromDrop } from '@/lib/uploads'

interface Item { name: string; path: string; is_dir: boolean; size: number; mtime: number; ext: string | null; mime: string | null }

function Frame({ title, children, right }: { title?: string; children: React.ReactNode; right?: React.ReactNode }) {
  return (
    <div className="flex min-h-full flex-col bg-bg">
      <header className="flex items-center gap-3 border-b border-line bg-surface px-4 py-3 md:px-8">
        <div className="flex h-8 w-8 items-center justify-center rounded-lg bg-primary"><Layers className="h-[18px] w-[18px] text-white" aria-hidden /></div>
        <div className="min-w-0"><div className="text-[11px] font-semibold uppercase tracking-wider text-muted">Shared with you via Stash</div>{title && <h1 className="truncate text-base font-semibold">{title}</h1>}</div>
        <div className="ml-auto">{right}</div>
      </header>
      <main className="mx-auto w-full max-w-4xl flex-1 px-4 py-6 md:px-8">{children}</main>
    </div>
  )
}

function srcFor(token: string, it: { name: string; ext: string | null; mime: string | null; size?: number; path: string }): PreviewSource {
  const url = (dl: boolean) => urls.pub(token, 'content', { path: it.path, download: dl ? 1 : undefined })
  return {
    name: it.name, ext: it.ext, mime: it.mime, size: it.size, contentUrl: url(false), downloadUrl: url(true),
    loadText: async (max) => {
      const r = await fetch(url(false), { headers: { Range: `bytes=0-${max - 1}` } })
      const total = Number((r.headers.get('content-range') ?? '').split('/')[1] ?? 0)
      return { text: await r.text(), truncated: r.status === 206 && total > max }
    },
  }
}

export function PublicSharePage() {
  const { token = '' } = useParams()
  const [pw, setPw] = useState('')
  const [pwErr, setPwErr] = useState<unknown>(null)
  const [busy, setBusy] = useState(false)
  const info = useQuery({ queryKey: ['pub', token], queryFn: () => api.get<PublicShare>(`/public/shares/${token}`), retry: false })

  if (info.isLoading) return <Frame><div className="flex justify-center py-24"><Spinner className="h-7 w-7" /></div></Frame>
  if (info.isError) {
    const e = info.error as ApiError
    return <Frame><Empty icon={<FileX2 className="h-6 w-6" />} title={e.status === 410 ? 'This link is no longer active' : 'This link isn’t available'}>{e.status === 410 ? e.message : 'It may have been revoked, or the address is wrong.'}</Empty></Frame>
  }
  const d = info.data!
  if (d.requires_password && !d.authed) {
    const go = async (e: FormEvent) => {
      e.preventDefault(); setBusy(true); setPwErr(null)
      try { await api.post(`/public/shares/${token}/auth`, { password: pw }); await info.refetch() } catch (x) { setPwErr(x) } finally { setBusy(false) }
    }
    return (
      <Frame>
        <form onSubmit={go} className="mx-auto mt-12 flex max-w-sm flex-col gap-4 rounded-2xl border border-line bg-surface p-6">
          <div className="flex items-center gap-3"><div className="flex h-10 w-10 items-center justify-center rounded-full bg-primary-soft text-primary-ink"><Lock className="h-5 w-5" /></div><div><h2 className="text-base font-semibold">Password required</h2><p className="text-sm text-muted">The owner protected this link.</p></div></div>
          <Field label="Password" htmlFor="sp"><Input id="sp" type="password" autoFocus value={pw} onChange={(e) => setPw(e.target.value)} /></Field>
          <ErrorNote error={pwErr} />
          <Button variant="primary" size="lg" type="submit" loading={busy}>Continue</Button>
        </form>
      </Frame>
    )
  }
  if (d.mode === 'upload') return <Dropbox token={token} name={d.name ?? 'Folder'} />
  if (!d.is_dir) return <SingleFile token={token} d={d} />
  return <FolderShare token={token} d={d} />
}

function SingleFile({ token, d }: { token: string; d: PublicShare }) {
  const s = srcFor(token, { name: d.name ?? 'file', ext: d.ext ?? null, mime: d.mime ?? null, size: d.size, path: '/' })
  return (
    <Frame title={d.name} right={<a href={s.downloadUrl}><Button variant="primary" icon={<Download className="h-4 w-4" />}>Download{d.size ? ` (${bytes(d.size)})` : ''}</Button></a>}>
      <div className="h-[calc(100vh-170px)] min-h-[320px] overflow-hidden rounded-xl border border-line bg-surface"><FileViewer s={s} /></div>
      {d.expires_at && <p className="mt-3 text-xs text-muted">This link expires {dateTime(d.expires_at)}.</p>}
    </Frame>
  )
}

function FolderShare({ token, d }: { token: string; d: PublicShare }) {
  const [sp, setSp] = useSearchParams()
  const sub = sp.get('p') ?? '/'
  const [preview, setPreview] = useState<Item | null>(null)
  const list = useQuery({ queryKey: ['pub-list', token, sub], queryFn: () => api.get<{ items: Item[] }>(`/public/shares/${token}/list`, { path: sub }) })
  const parts = sub.split('/').filter(Boolean)
  const nav = (p: string) => setSp(p === '/' ? {} : { p })
  const items = list.data?.items ?? []
  const images = items.filter((i) => !i.is_dir && /^(jpg|jpeg|png|gif|webp)$/.test(i.ext ?? ''))
  const idx = preview ? items.filter((i) => !i.is_dir && previewable({ is_dir: false, ext: i.ext, mime: i.mime, name: i.name })).findIndex((i) => i.path === preview.path) : -1
  void images
  return (
    <Frame title={d.name} right={<a href={`/api/v1/public/shares/${token}/zip${sub !== '/' ? `?path=${encodeURIComponent(sub)}` : ''}`}><Button variant="primary" icon={<Download className="h-4 w-4" />}>Download all (.zip)</Button></a>}>
      <nav aria-label="Folder path" className="mb-4 flex flex-wrap items-center gap-1 text-sm text-muted">
        <button className="rounded px-1.5 py-0.5 font-semibold text-fg hover:bg-surface-2" onClick={() => nav('/')}>{d.name}</button>
        {parts.map((p, i) => (<span key={i} className="flex items-center gap-1"><ChevronRight className="h-3.5 w-3.5" /><button className="rounded px-1.5 py-0.5 hover:bg-surface-2 hover:text-fg" onClick={() => nav('/' + parts.slice(0, i + 1).join('/'))}>{p}</button></span>))}
      </nav>
      <div className="overflow-hidden rounded-xl border border-line bg-surface">
        {list.isLoading ? <div className="flex justify-center py-16"><Spinner /></div> : list.isError ? <div className="p-5"><ErrorNote error={list.error} /></div> : items.length === 0 ? <Empty title="This folder is empty" /> : (
          <ul>
            {items.map((it) => (
              <li key={it.path}>
                <button onClick={() => (it.is_dir ? nav(it.path) : previewable({ is_dir: false, ext: it.ext, mime: it.mime, name: it.name }) ? setPreview(it) : (window.location.href = srcFor(token, it).downloadUrl))}
                  className="grid w-full grid-cols-[40px_minmax(0,1fr)] items-center gap-3 border-b border-line/60 px-4 py-2.5 text-left hover:bg-surface-2/60 sm:grid-cols-[40px_minmax(0,1fr)_130px_90px]">
                  {it.is_dir ? <FolderGlyph size={24} /> : <ExtBadge e={{ ext: it.ext, is_dir: false }} />}
                  <span className="truncate text-sm font-medium">{it.name}</span>
                  <span className="hidden text-[13px] text-muted sm:block">{date(it.mtime)}</span>
                  <span className="hidden text-right text-[13px] text-muted sm:block">{it.is_dir ? '—' : bytes(it.size)}</span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
      {d.expires_at && <p className="mt-3 text-xs text-muted">This link expires {dateTime(d.expires_at)}.</p>}
      <D.Root open={!!preview} onOpenChange={(b) => !b && setPreview(null)}>
        <D.Portal><D.Overlay className="fixed inset-0 z-50 bg-black/60" />
          <D.Content aria-describedby={undefined} className="fixed inset-2 z-50 flex flex-col overflow-hidden rounded-2xl border border-line bg-surface shadow-pop sm:inset-6">
            <header className="flex items-center gap-2 border-b border-line px-4 py-2.5">
              <D.Title className="min-w-0 flex-1 truncate text-sm font-semibold">{preview?.name}</D.Title>
              {preview && <a href={srcFor(token, preview).downloadUrl} className="inline-flex h-9 items-center gap-2 rounded-lg px-3 text-sm font-semibold text-fg-2 hover:bg-surface-2"><Download className="h-4 w-4" />Download</a>}
              <D.Close aria-label="Close preview" className="inline-flex h-9 w-9 items-center justify-center rounded-lg hover:bg-surface-2"><X className="h-5 w-5" /></D.Close>
            </header>
            <div className="min-h-0 flex-1">{preview && <FileViewer key={preview.path} s={srcFor(token, preview)} />}</div>
            <span className="sr-only">{idx}</span>
          </D.Content></D.Portal>
      </D.Root>
    </Frame>
  )
}

interface UpState { name: string; size: number; sent: number; status: 'uploading' | 'done' | 'error'; error?: string; saved?: string }

function Dropbox({ token, name }: { token: string; name: string }) {
  const [ups, setUps] = useState<UpState[]>([])
  const [over, setOver] = useState(false)
  const input = useRef<HTMLInputElement>(null)
  const send = useCallback((files: File[]) => {
    for (const f of files) {
      const idx = { v: -1 }
      setUps((u) => { idx.v = u.length; return [...u, { name: f.name, size: f.size, sent: 0, status: 'uploading' }] })
      const x = new XMLHttpRequest()
      x.open('PUT', urls.pub(token, 'upload', { name: f.name }))
      const upd = (p: Partial<UpState>) => setUps((u) => u.map((s, i) => (i === idx.v ? { ...s, ...p } : s)))
      x.upload.onprogress = (e) => upd({ sent: e.loaded })
      x.onload = () => { let j: { name?: string; message?: string } = {}; try { j = JSON.parse(x.responseText) } catch { /* */ } x.status === 200 ? upd({ status: 'done', sent: f.size, saved: j.name }) : upd({ status: 'error', error: j.message ?? `HTTP ${x.status}` }) }
      x.onerror = () => upd({ status: 'error', error: 'Network error' })
      setTimeout(() => x.send(f), 0)
    }
  }, [token])
  return (
    <Frame title={name}>
      <div className="mx-auto max-w-xl">
        <div onDragOver={(e) => { e.preventDefault(); setOver(true) }} onDragLeave={() => setOver(false)}
          onDrop={async (e) => { e.preventDefault(); setOver(false); const fs = await filesFromDrop(e.dataTransfer); send(fs.map((f) => f.file)) }}
          className={`flex flex-col items-center gap-3 rounded-2xl border-2 border-dashed px-6 py-14 text-center transition ${over ? 'border-primary bg-primary-soft' : 'border-line-strong bg-surface'}`}>
          <div className="flex h-12 w-12 items-center justify-center rounded-full bg-primary-soft text-primary-ink"><Upload className="h-6 w-6" /></div>
          <h2 className="text-lg font-semibold">Upload files to “{name}”</h2>
          <p className="max-w-sm text-sm text-muted">Drop files here, or choose them from your device. The owner will see them; you won’t be able to browse or download what’s in the folder.</p>
          <input ref={input} type="file" multiple hidden onChange={(e) => { send(Array.from(e.target.files ?? [])); e.target.value = '' }} />
          <Button variant="primary" size="lg" onClick={() => input.current?.click()}>Choose files</Button>
        </div>
        {ups.length > 0 && (
          <ul className="mt-5 flex flex-col gap-2" aria-live="polite">
            {ups.map((u, i) => (
              <li key={i} className="flex items-center gap-3 rounded-xl border border-line bg-surface px-4 py-3">
                {u.status === 'done' ? <CheckCircle2 className="h-5 w-5 shrink-0 text-ok" /> : u.status === 'error' ? <AlertCircle className="h-5 w-5 shrink-0 text-danger" /> : <Spinner className="h-5 w-5" />}
                <div className="min-w-0 flex-1"><div className="truncate text-sm font-medium">{u.saved ?? u.name}</div>
                  {u.status === 'uploading' ? <Progress value={u.size ? u.sent / u.size : 1} className="mt-1.5" /> : <div className={`text-xs ${u.status === 'error' ? 'text-danger' : 'text-muted'}`}>{u.status === 'error' ? u.error : `Uploaded · ${bytes(u.size)}`}</div>}</div>
              </li>
            ))}
          </ul>
        )}
      </div>
    </Frame>
  )
}
