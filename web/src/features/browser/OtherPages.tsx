import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Clock, ExternalLink, Link2, RotateCcw, Trash2, Users } from 'lucide-react'
import { useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { ConfirmDialog } from '@/components/dialog'
import { ExtBadge, FolderGlyph } from '@/components/FileIcon'
import { Badge, Button, CopyButton, Empty, Spinner } from '@/components/ui'
import { api, urls } from '@/lib/api'
import { filesUrl, parentPath } from '@/lib/files'
import { ago, bytes, date, plural } from '@/lib/format'
import { toast } from '@/lib/store'
import type { Entry, Share, TrashItem, UserShare } from '@/lib/types'
import { ShareDialog } from '@/features/shares/ShareDialog'
import { useFileOps } from './ops'

function PageShell({ title, actions, children }: { title: string; actions?: React.ReactNode; children: React.ReactNode }) {
  return (
    <div className="mx-auto flex max-w-6xl flex-col gap-4 px-4 py-6 md:px-8">
      <div className="flex flex-wrap items-center gap-3"><h1 className="text-xl font-semibold tracking-tight">{title}</h1><div className="ml-auto flex gap-2">{actions}</div></div>
      {children}
    </div>
  )
}

export function RecentPage() {
  const nav = useNavigate()
  const q = useQuery({ queryKey: ['recent'], queryFn: () => api.get<{ items: Entry[] }>('/recent', { limit: 100 }) })
  return (
    <PageShell title="Recent">
      <div className="overflow-hidden rounded-xl border border-line bg-surface">
        {q.isLoading ? <div className="flex justify-center py-16"><Spinner /></div> : q.data!.items.length === 0 ? <Empty icon={<Clock className="h-6 w-6" />} title="No recent files" /> : (
          <ul>
            {q.data!.items.map((e) => (
              <li key={e.path}>
                <button onClick={() => nav(`${filesUrl(parentPath(e.path))}?preview=${encodeURIComponent(e.path)}`)} className="grid w-full grid-cols-[40px_minmax(0,1fr)] items-center gap-3 border-b border-line/60 px-4 py-2.5 text-left hover:bg-surface-2/60 sm:grid-cols-[40px_minmax(0,1fr)_minmax(0,1fr)_120px_90px]">
                  <ExtBadge e={e} />
                  <span className="truncate text-sm font-medium">{e.name}</span>
                  <span className="hidden truncate text-[13px] text-muted sm:block">{parentPath(e.path)}</span>
                  <span className="hidden text-[13px] text-muted sm:block">{date(e.mtime)}</span>
                  <span className="hidden text-right text-[13px] text-muted sm:block">{bytes(e.size)}</span>
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </PageShell>
  )
}

export function SharedWithMePage() {
  const nav = useNavigate()
  const qc = useQueryClient()
  const q = useQuery({ queryKey: ['user-shares'], queryFn: () => api.get<{ with_me: UserShare[]; by_me: UserShare[] }>('/shares/users') })
  const refresh = () => { void qc.invalidateQueries({ queryKey: ['user-shares'] }) }
  const open = (s: UserShare) => nav(s.is_dir ? filesUrl(s.path) : `${filesUrl(parentPath(s.path))}?preview=${encodeURIComponent(s.path)}`)
  const row = (s: UserShare, who: string, action: React.ReactNode) => (
    <li key={s.id} className="flex items-center gap-3 border-b border-line/60 px-4 py-2.5 last:border-b-0">
      <button onClick={() => open(s)} className="flex min-w-0 flex-1 items-center gap-3 text-left">
        {s.is_dir ? <FolderGlyph size={24} /> : <ExtBadge e={{ ...s, is_dir: false } as unknown as Entry} />}
        <span className="min-w-0"><span className="block truncate text-sm font-medium">{s.name}</span><span className="block truncate text-xs text-muted">{who} · {s.is_dir ? 'Folder' : bytes(s.size)} · {ago(s.created_at)}</span></span>
      </button>
      <Badge tone={s.effective === 'write' ? 'primary' : 'neutral'}>{s.effective === 'write' ? 'Can edit' : 'Can view'}</Badge>
      {action}
    </li>
  )
  const withMe = q.data?.with_me ?? []
  const byMe = q.data?.by_me ?? []
  return (
    <PageShell title="Shared with me">
      <div className="overflow-hidden rounded-xl border border-line bg-surface">
        {q.isLoading ? <div className="flex justify-center py-16"><Spinner /></div> : withMe.length === 0 ? <Empty icon={<Users className="h-6 w-6" />} title="Nothing shared with you yet">When someone on this server shares a file or folder with you, it shows up here.</Empty> : (
          <ul>{withMe.map((s) => row(s, `from ${s.owner.name}`, <Button size="sm" variant="ghost" onClick={async () => { await api.del(`/shares/users/${s.id}`); toast('Left the share'); refresh() }}>Leave</Button>))}</ul>
        )}
      </div>
      {byMe.length > 0 && (<>
        <h2 className="mt-4 text-sm font-semibold">Shared by you</h2>
        <div className="overflow-hidden rounded-xl border border-line bg-surface">
          <ul>{byMe.map((s) => row(s, `with ${s.user.name}`, <Button size="sm" variant="ghost" onClick={async () => { await api.del(`/shares/users/${s.id}`); toast('Stopped sharing'); refresh() }}>Stop</Button>))}</ul>
        </div>
      </>)}
    </PageShell>
  )
}

export function TrashPage() {
  const qc = useQueryClient()
  const ops = useFileOps()
  const q = useQuery({ queryKey: ['trash'], queryFn: () => api.get<{ items: TrashItem[]; retention_days: number }>('/trash') })
  const [confirm, setConfirm] = useState<'empty' | TrashItem | null>(null)
  const restore = useMutation({
    mutationFn: (id: number) => api.post<{ restored: string[]; errors: { error: string }[] }>('/trash/restore', { ids: [id] }),
    onSuccess: (r) => { if (r.errors?.length) toast(r.errors[0].error, 'error'); else toast('Restored', 'ok'); void qc.invalidateQueries({ queryKey: ['trash'] }); ops.refresh() },
  })
  const items = q.data?.items ?? []
  return (
    <PageShell title="Trash" actions={items.length > 0 && <Button variant="danger" onClick={() => setConfirm('empty')}>Empty trash</Button>}>
      <p className="-mt-2 text-sm text-muted">Deleted items stay here for {q.data?.retention_days ?? 30} days, then are removed for good.</p>
      <div className="overflow-hidden rounded-xl border border-line bg-surface">
        {q.isLoading ? <div className="flex justify-center py-16"><Spinner /></div> : items.length === 0 ? <Empty icon={<Trash2 className="h-6 w-6" />} title="Trash is empty">Files you delete will show up here so you can restore them.</Empty> : (
          <ul>
            {items.map((t) => (
              <li key={t.id} className="flex items-center gap-3 border-b border-line/60 px-4 py-2.5">
                {t.is_dir ? <FolderGlyph size={24} /> : <ExtBadge e={{ ext: t.ext, is_dir: false }} />}
                <div className="min-w-0 flex-1"><div className="truncate text-sm font-medium">{t.name}</div><div className="truncate text-xs text-muted">from {parentPath(t.original_path)} · deleted {ago(t.trashed_at)}{t.trashed_by ? ` by ${t.trashed_by}` : ''} · {t.is_dir ? 'Folder' : bytes(t.size)}</div></div>
                <Button size="sm" icon={<RotateCcw className="h-3.5 w-3.5" />} loading={restore.isPending && restore.variables === t.id} onClick={() => restore.mutate(t.id)}>Restore</Button>
                <Button size="sm" variant="danger" onClick={() => setConfirm(t)}>Delete forever</Button>
              </li>
            ))}
          </ul>
        )}
      </div>
      <ConfirmDialog open={!!confirm} onOpenChange={(b) => !b && setConfirm(null)} danger confirm={confirm === 'empty' ? 'Empty trash' : 'Delete forever'}
        title={confirm === 'empty' ? 'Empty the trash?' : 'Delete forever?'}
        body={confirm === 'empty' ? `All ${plural(items.length, 'item')} will be permanently deleted. This can’t be undone.` : `“${(confirm as TrashItem | null)?.name}” will be permanently deleted. This can’t be undone.`}
        onConfirm={async () => { if (confirm === 'empty') await api.post('/trash/empty'); else if (confirm) await api.del(`/trash/${confirm.id}`); await qc.invalidateQueries({ queryKey: ['trash'] }) }} />
    </PageShell>
  )
}

export function SharedLinksPage() {
  const qc = useQueryClient()
  const q = useQuery({ queryKey: ['shares', 'mine'], queryFn: () => api.get<{ items: Share[] }>('/shares') })
  const [edit, setEdit] = useState<Share | null>(null)
  const [revoke, setRevoke] = useState<Share | null>(null)
  const items = q.data?.items ?? []
  return (
    <PageShell title="Shared links">
      <div className="overflow-hidden rounded-xl border border-line bg-surface">
        {q.isLoading ? <div className="flex justify-center py-16"><Spinner /></div> : items.length === 0 ? <Empty icon={<Link2 className="h-6 w-6" />} title="No shared links">Right-click a file or folder and choose Share to create one.</Empty> : (
          <ul>
            {items.map((s) => {
              const expired = s.expires_at && s.expires_at < Date.now() / 1000
              return (
                <li key={s.id} className="flex flex-wrap items-center gap-3 border-b border-line/60 px-4 py-3">
                  <div className="min-w-[200px] flex-1">
                    <div className="flex items-center gap-2"><span className="truncate text-sm font-semibold">{s.name}</span>
                      <Badge tone={s.mode === 'upload' ? 'warn' : 'primary'}>{s.mode === 'upload' ? 'Dropbox' : 'View'}</Badge>
                      {s.has_password && <Badge>Password</Badge>}{expired && <Badge tone="bad">Expired</Badge>}</div>
                    <div className="truncate text-xs text-muted">{s.path} · {plural(s.views, 'view')}{s.max_downloads ? ` · ${s.downloads}/${s.max_downloads} downloads` : ` · ${plural(s.downloads, 'download')}`} · {s.expires_at ? `expires ${date(s.expires_at)}` : 'never expires'}</div>
                  </div>
                  <CopyButton text={urls.share(s.token)} label="Copy link" />
                  <a href={`/s/${s.token}`} target="_blank" rel="noreferrer" aria-label="Open link in new tab" className="inline-flex h-8 w-8 items-center justify-center rounded-lg text-muted hover:bg-surface-2"><ExternalLink className="h-4 w-4" /></a>
                  <Button size="sm" onClick={() => setEdit(s)}>Manage</Button>
                  <Button size="sm" variant="danger" onClick={() => setRevoke(s)}>Revoke</Button>
                </li>
              )
            })}
          </ul>
        )}
      </div>
      <ShareDialog path={edit?.path ?? null} isDir={edit?.mode === 'upload' || !/\.[^/]+$/.test(edit?.path ?? '')} onClose={() => { setEdit(null); void qc.invalidateQueries({ queryKey: ['shares'] }) }} />
      <ConfirmDialog open={!!revoke} onOpenChange={(b) => !b && setRevoke(null)} danger confirm="Revoke link" title="Revoke this link?" body={`Anyone using the link to “${revoke?.name}” will lose access immediately.`}
        onConfirm={async () => { await api.del(`/shares/${revoke!.id}`); await qc.invalidateQueries({ queryKey: ['shares'] }) }} />
    </PageShell>
  )
}
