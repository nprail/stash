import { useQueryClient } from '@tanstack/react-query'
import { api, urls } from '@/lib/api'
import { toast } from '@/lib/store'
import type { Entry } from '@/lib/types'

interface OpResult { done: string[]; errors: { path: string; error: string }[] }

export function useFileOps() {
  const qc = useQueryClient()
  const refresh = () => {
    void qc.invalidateQueries({ queryKey: ['files'] })
    void qc.invalidateQueries({ queryKey: ['recent'] })
    void qc.invalidateQueries({ queryKey: ['trash'] })
    void qc.invalidateQueries({ queryKey: ['quick'] })
  }
  const report = (r: OpResult, verb: string) => {
    if (r.errors.length) toast(`${r.errors[0].error}${r.errors.length > 1 ? ` (+${r.errors.length - 1} more)` : ''}`, 'error')
    if (r.done.length) toast(`${verb} ${r.done.length === 1 ? '1 item' : `${r.done.length} items`}`, 'ok')
  }
  return {
    refresh,
    trash: async (paths: string[]) => { const r = await api.post<OpResult>('/files/delete', { paths }); refresh(); report(r, 'Moved to trash:') },
    move: async (paths: string[], dest: string) => { const r = await api.post<OpResult>('/files/move', { paths, dest }); refresh(); report(r, 'Moved') },
    copy: async (paths: string[], dest: string) => { const r = await api.post<OpResult>('/files/copy', { paths, dest }); refresh(); report(r, 'Copied') },
    rename: async (path: string, name: string) => { await api.post('/files/rename', { path, name }); refresh() },
    mkdir: async (path: string) => { await api.post('/files/mkdir', { path }); refresh() },
  }
}

export function download(items: Pick<Entry, 'path' | 'is_dir'>[]) {
  const href = items.length === 1 && !items[0].is_dir ? urls.content(items[0].path, true) : urls.zip(items.map((i) => i.path))
  const a = document.createElement('a')
  a.href = href
  a.rel = 'noopener'
  document.body.appendChild(a)
  a.click()
  a.remove()
}
