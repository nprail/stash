import { create } from 'zustand'
import { queryClient } from './queryClient'
import { toast } from './store'
import { getCsrf } from './api'

export interface Upload {
  id: string; name: string; dest: string; file: File; size: number; uploaded: number
  status: 'queued' | 'uploading' | 'done' | 'error' | 'cancelled'; error?: string; startedAt?: number; abort?: AbortController; finalPath?: string
}
interface St {
  items: Upload[]; open: boolean
  enqueue: (files: { file: File; dest: string }[]) => void
  cancel: (id: string) => void
  clearDone: () => void
  retry: (id: string) => void
  setOpen: (b: boolean) => void
}


const CONCURRENCY = 2
const upd = (id: string, p: Partial<Upload>) => useUploads.setState((s) => ({ items: s.items.map((u) => (u.id === id ? { ...u, ...p } : u)) }))

export const useUploads = create<St>((set, get) => ({
  items: [], open: true,
  setOpen: (open) => set({ open }),
  enqueue: (files) => {
    const add: Upload[] = files.map((f) => ({ id: crypto.randomUUID(), name: f.dest.split('/').pop() ?? f.file.name, dest: f.dest, file: f.file, size: f.file.size, uploaded: 0, status: 'queued' }))
    set((s) => ({ items: [...s.items.filter((u) => u.status !== 'done' || Date.now() - (u.startedAt ?? 0) < 60_000), ...add], open: true }))
    pump()
  },
  cancel: (id) => {
    get().items.find((u) => u.id === id)?.abort?.abort()
    upd(id, { status: 'cancelled' })
  },
  retry: (id) => { upd(id, { status: 'queued', error: undefined, uploaded: 0 }); pump() },
  clearDone: () => set((s) => ({ items: s.items.filter((u) => u.status === 'queued' || u.status === 'uploading') })),
}))

function pump() {
  const { items } = useUploads.getState()
  const running = items.filter((u) => u.status === 'uploading').length
  const next = items.filter((u) => u.status === 'queued').slice(0, Math.max(0, CONCURRENCY - running))
  for (const u of next) { upd(u.id, { status: 'uploading', startedAt: Date.now() }); void run(u.id) }
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms))

function patchChunk(id: string, offset: number, blob: Blob, signal: AbortSignal, onProgress: (n: number) => void): Promise<{ status: number; body: any }> {
  return new Promise((resolve, reject) => {
    const x = new XMLHttpRequest()
    x.open('PATCH', `/api/v1/uploads/${id}`)
    x.setRequestHeader('Upload-Offset', String(offset))
    x.setRequestHeader('Content-Type', 'application/offset+octet-stream')
    const c = getCsrf(); if (c) x.setRequestHeader('X-CSRF-Token', c)
    x.upload.onprogress = (e) => onProgress(e.loaded)
    x.onload = () => { let b: any = null; try { b = JSON.parse(x.responseText) } catch { /* */ } resolve({ status: x.status, body: b }) }
    x.onerror = () => reject(new Error('network error'))
    x.onabort = () => reject(new DOMException('aborted', 'AbortError'))
    signal.addEventListener('abort', () => x.abort())
    x.send(blob)
  })
}

async function jfetch(method: string, url: string, body?: unknown, signal?: AbortSignal) {
  const headers: Record<string, string> = {}
  if (body !== undefined) headers['Content-Type'] = 'application/json'
  if (method !== 'GET' && getCsrf()) headers['X-CSRF-Token'] = getCsrf()!
  const r = await fetch(url, { method, headers, body: body !== undefined ? JSON.stringify(body) : undefined, signal, credentials: 'same-origin' })
  let j: any = null
  try { j = await r.json() } catch { /* */ }
  return { status: r.status, body: j }
}

async function run(id: string) {
  const u = useUploads.getState().items.find((x) => x.id === id)
  if (!u) return
  const ctrl = new AbortController()
  upd(id, { abort: ctrl })
  let uploadId: string | null = null
  try {
    const c = await jfetch('POST', '/api/v1/uploads', { path: u.dest, size: u.size }, ctrl.signal)
    if (c.status !== 200) throw new Error(c.body?.message ?? `HTTP ${c.status}`)
    uploadId = c.body.id
    let offset: number = c.body.offset
    let finalPath: string | undefined = c.body.path
    let done: boolean = c.body.done
    const chunk: number = c.body.chunk_size ?? 8 * 1024 * 1024
    let failures = 0
    while (!done) {
      if (ctrl.signal.aborted) throw new DOMException('aborted', 'AbortError')
      const end = Math.min(u.size, offset + chunk)
      const base = offset
      try {
        const r = await patchChunk(uploadId!, offset, u.file.slice(offset, end), ctrl.signal, (loaded) => upd(id, { uploaded: base + loaded }))
        if (r.status === 200) { offset = r.body.offset; done = r.body.done; finalPath = r.body.path ?? finalPath; failures = 0; upd(id, { uploaded: offset }) }
        else if (r.status === 409 && typeof r.body?.offset === 'number') { offset = r.body.offset; upd(id, { uploaded: offset }) }
        else throw new Error(r.body?.message ?? `HTTP ${r.status}`)
      } catch (e) {
        if ((e as Error).name === 'AbortError') throw e
        if (++failures > 5) throw e
        await sleep(500 * 2 ** failures)
        const st = await jfetch('GET', `/api/v1/uploads/${uploadId}`, undefined, ctrl.signal) // resume from the server's offset
        if (st.status === 200) { offset = st.body.offset; upd(id, { uploaded: offset }) }
      }
    }
    upd(id, { status: 'done', uploaded: u.size, finalPath, startedAt: Date.now() })
  } catch (e) {
    if ((e as Error).name === 'AbortError') {
      if (uploadId) void jfetch('DELETE', `/api/v1/uploads/${uploadId}`)
    } else {
      upd(id, { status: 'error', error: (e as Error).message })
      toast(`Upload failed: ${u.name} — ${(e as Error).message}`, 'error')
    }
  } finally {
    const rest = useUploads.getState().items
    if (!rest.some((x) => x.status === 'queued' || x.status === 'uploading')) {
      void queryClient.invalidateQueries({ queryKey: ['files'] })
      void queryClient.invalidateQueries({ queryKey: ['recent'] })
      void queryClient.invalidateQueries({ queryKey: ['index-status'] })
    }
    pump()
  }
}

/** Read dropped items, descending into directories. Returns files with their relative path. */
export async function filesFromDrop(dt: DataTransfer): Promise<{ file: File; rel: string }[]> {
  const out: { file: File; rel: string }[] = []
  const walk = async (entry: any, prefix: string): Promise<void> => {
    if (entry.isFile) {
      const file: File = await new Promise((res, rej) => entry.file(res, rej))
      out.push({ file, rel: prefix + file.name })
    } else if (entry.isDirectory) {
      const reader = entry.createReader()
      const read = (): Promise<any[]> => new Promise((res, rej) => reader.readEntries(res, rej))
      let batch: any[]
      do { batch = await read(); for (const e of batch) await walk(e, prefix + entry.name + '/') } while (batch.length)
    }
  }
  const entries = Array.from(dt.items).map((i) => (i as any).webkitGetAsEntry?.()).filter(Boolean)
  if (entries.length) { for (const e of entries) await walk(e, '') }
  else for (const f of Array.from(dt.files)) out.push({ file: f, rel: f.name })
  return out
}
