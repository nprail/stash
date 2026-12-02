import { useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect, useState } from 'react'
import { Dialog } from '@/components/dialog'
import { Badge, Button, CopyButton, ErrorNote, Field, Input, Select, Spinner, Toggle } from '@/components/ui'
import { api, urls } from '@/lib/api'
import { baseName, parentPath } from '@/lib/files'
import { ago, dateTime, plural } from '@/lib/format'
import { useMe } from '@/lib/hooks'
import { toast } from '@/lib/store'
import type { Share, UserRow, UserShare } from '@/lib/types'

const EXPIRY = [['1', 'In 1 day'], ['7', 'In 7 days'], ['30', 'In 30 days'], ['0', 'Never']] as const

export function ShareDialog({ path, isDir, onClose }: { path: string | null; isDir: boolean; onClose: () => void }) {
  const open = path !== null
  const qc = useQueryClient()
  const me = useMe().data
  const admin = me?.user.role === 'admin'
  const q = useQuery({ queryKey: ['shares', path], enabled: open, queryFn: () => api.get<{ items: Share[] }>('/shares', { path: path! }) })
  const users = useQuery({ queryKey: ['users'], enabled: open && admin, queryFn: () => api.get<{ users: UserRow[] }>('/users') })
  const share = q.data?.items[0]
  const dir = useQuery({ queryKey: ['directory'], enabled: open, queryFn: () => api.get<{ users: { id: number; name: string }[] }>('/directory/users') })
  const us = useQuery({ queryKey: ['user-shares'], enabled: open, queryFn: () => api.get<{ by_me: UserShare[]; with_me: UserShare[] }>('/shares/users') })
  const mine = (us.data?.by_me ?? []).filter((s) => s.path === path)
  const [who, setWho] = useState('')
  const [lvl, setLvl] = useState<'read' | 'write'>('read')
  const [mode, setMode] = useState('view')
  const [exp, setExp] = useState('7')
  const [pw, setPw] = useState('')
  const [limit, setLimit] = useState('')
  const [err, setErr] = useState<unknown>(null)
  const [busy, setBusy] = useState(false)

  useEffect(() => {
    if (!share) { setMode('view'); setPw(''); setLimit(''); return }
    setMode(share.mode)
    setLimit(share.max_downloads ? String(share.max_downloads) : '')
    setPw('')
    if (!share.expires_at) setExp('0')
    else { const d = Math.round((share.expires_at - Date.now() / 1000) / 86400); setExp(d <= 1 ? '1' : d <= 7 ? '7' : '30') }
  }, [share?.id, share?.mode, share?.expires_at, share?.max_downloads])

  const refresh = () => { void qc.invalidateQueries({ queryKey: ['shares'] }); void qc.invalidateQueries({ queryKey: ['user-shares'] }) }
  const run = async (fn: () => Promise<unknown>) => { setBusy(true); setErr(null); try { await fn(); refresh() } catch (e) { setErr(e) } finally { setBusy(false) } }
  const patch = (body: Record<string, unknown>) => share && run(() => api.patch(`/shares/${share.id}`, body))

  const name = path ? baseName(path) : ''
  const people = (() => {
    if (!admin || !users.data || !path) return null
    const drive = path.split('/')[1]
    const rel = '/' + path.split('/').slice(2).join('/')
    return users.data.users.filter((u) => !u.disabled && (u.role === 'admin' || u.grants.some((g) => g.drive === drive && g.level !== 'none' && (g.path === '/' || rel === g.path || rel.startsWith(g.path + '/')))))
      .map((u) => ({ name: u.name, role: u.role === 'admin' ? 'Administrator' : u.grants.find((g) => g.drive === drive && (g.path === '/' || rel === g.path || rel.startsWith(g.path + '/')))?.level === 'write' ? 'Can edit' : 'Can view' }))
  })()

  return (
    <Dialog open={open} onOpenChange={(b) => { if (!b) onClose() }} wide title={`Share “${name}”`} description={path ? `${parentPath(path).replace(/^\//, '').replace(/\//g, ' / ') || 'Drives'} · ${isDir ? 'Folder' : 'File'}` : ''}
      footer={<>
        {share && <Button variant="danger" loading={busy} onClick={() => run(async () => { await api.del(`/shares/${share.id}`); toast('Link revoked') })}>Revoke link</Button>}
        <Button variant="primary" onClick={onClose}>Done</Button>
      </>}>
      {q.isLoading ? <div className="flex justify-center py-10"><Spinner /></div> : (
        <div className="flex flex-col gap-6 py-1">
          <section className="flex flex-col gap-3 rounded-xl border border-line p-4">
            <div><div className="text-sm font-semibold">Share with people on this server</div><div className="text-xs text-muted">They sign in with their own account and find it under “Shared with me”.</div></div>
            <form className="flex flex-wrap items-center gap-2" onSubmit={(e) => { e.preventDefault(); if (who) void run(async () => { await api.post('/shares/users', { path, user_id: Number(who), level: lvl }); setWho(''); toast('Shared', 'ok') }) }}>
              <Select aria-label="Person" value={who} onChange={(e) => setWho(e.target.value)} className="h-9 min-w-0 flex-1 text-[13px]">
                <option value="">Choose a person…</option>
                {(dir.data?.users ?? []).filter((u) => !mine.some((m) => m.user.id === u.id)).map((u) => <option key={u.id} value={u.id}>{u.name}</option>)}
              </Select>
              <Select aria-label="Access level" value={lvl} onChange={(e) => setLvl(e.target.value as 'read' | 'write')} className="h-9 w-auto text-[13px]"><option value="read">Can view</option><option value="write">Can edit</option></Select>
              <Button type="submit" variant="primary" disabled={!who} loading={busy}>Share</Button>
            </form>
            {mine.length > 0 && (
              <ul className="flex flex-col gap-1.5">
                {mine.map((m) => (
                  <li key={m.id} className="flex items-center gap-3 text-sm">
                    <Avatar n={m.user.name} /><span className="flex-1 truncate font-medium">{m.user.name}</span>
                    <Select aria-label={`Access for ${m.user.name}`} value={m.level} onChange={(e) => void run(() => api.patch(`/shares/users/${m.id}`, { level: e.target.value }))} className="h-8 w-auto text-[13px]"><option value="read">Can view</option><option value="write">Can edit</option></Select>
                    <button aria-label={`Stop sharing with ${m.user.name}`} className="rounded-lg px-2 py-1 text-xs font-medium text-danger hover:bg-surface-2" onClick={() => void run(async () => { await api.del(`/shares/users/${m.id}`); toast('Stopped sharing') })}>Remove</button>
                  </li>
                ))}
              </ul>
            )}
          </section>
          <section>
            <h3 className="mb-2 text-[13px] font-semibold">People with access</h3>
            <ul className="flex flex-col gap-1.5">
              <li className="flex items-center gap-3 text-sm"><Avatar n={me?.user.name ?? '?'} /><span className="flex-1 font-medium">You</span><span className="text-xs text-muted">{me?.user.role === 'admin' ? 'Owner' : 'Member'}</span></li>
              {people?.filter((p) => p.name !== me?.user.name).map((p) => (
                <li key={p.name} className="flex items-center gap-3 text-sm"><Avatar n={p.name} /><span className="flex-1 font-medium">{p.name}</span><span className="text-xs text-muted">{p.role}</span></li>
              ))}
            </ul>
          </section>
          <section className="flex flex-col gap-4 rounded-xl border border-line p-4">
            <div className="flex items-center gap-3">
              <div className="flex-1"><div className="text-sm font-semibold">Anyone with the link</div><div className="text-xs text-muted">No account needed</div></div>
              <Toggle label="Link sharing" checked={!!share} disabled={busy} onChange={(on) => {
                if (on) void run(async () => { await api.post('/shares', { path, mode: 'view', expires_in_days: 7 }); toast('Link created', 'ok') })
                else if (share) void run(async () => { await api.del(`/shares/${share.id}`); toast('Link revoked') })
              }} />
            </div>
            {share && (<>
              <div className="flex items-center gap-2">
                <div className="min-w-0 flex-1 truncate rounded-lg border border-line bg-bg px-3 py-2.5 font-mono text-[13px]" data-testid="share-url">{urls.share(share.token)}</div>
                <CopyButton text={urls.share(share.token)} label="Copy link" />
              </div>
              <div className="grid gap-4 sm:grid-cols-2">
                <Field label="Access" htmlFor="s-mode">
                  <Select id="s-mode" value={mode} onChange={(e) => { setMode(e.target.value); void patch({ mode: e.target.value }) }}>
                    <option value="view">View and download</option>
                    {isDir && <option value="upload">Upload only (dropbox)</option>}
                  </Select>
                </Field>
                <Field label="Expires" htmlFor="s-exp">
                  <Select id="s-exp" value={exp} onChange={(e) => { setExp(e.target.value); void patch({ expires_at: e.target.value === '0' ? null : Math.floor(Date.now() / 1000) + Number(e.target.value) * 86400 }) }}>
                    {EXPIRY.map(([v, l]) => <option key={v} value={v}>{l}</option>)}
                  </Select>
                </Field>
                <Field label="Password" htmlFor="s-pw" hint={share.has_password ? <span className="flex items-center gap-2"><Badge tone="ok">Protected</Badge><button className="text-primary underline" onClick={() => void patch({ password: '' })}>Remove password</button></span> : undefined}>
                  <Input id="s-pw" type="password" autoComplete="new-password" placeholder={share.has_password ? 'Change password…' : 'None'} value={pw} onChange={(e) => setPw(e.target.value)} onBlur={() => { if (pw) { void patch({ password: pw }); setPw('') } }} />
                </Field>
                <Field label="Download limit" htmlFor="s-dl" hint={share.max_downloads ? `${share.downloads} of ${share.max_downloads} used` : undefined}>
                  <Input id="s-dl" inputMode="numeric" placeholder="Unlimited" value={limit} onChange={(e) => setLimit(e.target.value.replace(/\D/g, ''))}
                    onBlur={() => { const n = limit ? Number(limit) : null; if (n !== (share.max_downloads ?? null)) void patch({ max_downloads: n }) }} />
                </Field>
              </div>
              <div className="text-xs text-muted">
                Viewed {plural(share.views, 'time')}{share.last_viewed_at ? ` · last ${ago(share.last_viewed_at)}` : ''}
                {share.expires_at ? ` · expires ${dateTime(share.expires_at)}` : ''}
              </div>
            </>)}
          </section>
          <ErrorNote error={err} />
        </div>
      )}
    </Dialog>
  )
}

function Avatar({ n }: { n: string }) {
  return <span className="flex h-8 w-8 items-center justify-center rounded-full bg-surface-2 text-xs font-semibold text-fg-2">{n.slice(0, 2).toUpperCase()}</span>
}
