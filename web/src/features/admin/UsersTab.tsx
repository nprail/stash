import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { Plus, Trash2 } from 'lucide-react'
import { useEffect, useState } from 'react'
import { ConfirmDialog, Dialog, PromptDialog } from '@/components/dialog'
import { Badge, Button, Card, ErrorNote, Field, Input, Select, Spinner } from '@/components/ui'
import { api } from '@/lib/api'
import { useIndexStatus, useMe } from '@/lib/hooks'
import { toast } from '@/lib/store'
import type { Level, UserRow } from '@/lib/types'

export function UsersTab() {
  const qc = useQueryClient()
  const me = useMe().data!
  const q = useQuery({ queryKey: ['users'], queryFn: () => api.get<{ users: UserRow[] }>('/users') })
  const [add, setAdd] = useState(false)
  const [access, setAccess] = useState<UserRow | null>(null)
  const [reset, setReset] = useState<UserRow | null>(null)
  const [del, setDel] = useState<UserRow | null>(null)
  const [reset2fa, setReset2fa] = useState<UserRow | null>(null)
  const refresh = () => qc.invalidateQueries({ queryKey: ['users'] })
  const patch = async (id: number, body: object) => { try { await api.patch(`/users/${id}`, body); void refresh() } catch (e) { toast((e as Error).message, 'error') } }
  return (
    <Card className="flex flex-col gap-4 p-6">
      <div className="flex items-center"><h2 className="text-base font-semibold">Users</h2><Button className="ml-auto" size="sm" variant="primary" onClick={() => setAdd(true)}>Add user</Button></div>
      <p className="-mt-2 text-sm text-muted">Admins see everything. Other users only see folders you grant them; grants inherit down the tree, and the most specific one wins.</p>
      {q.isLoading ? <Spinner className="mx-auto my-8" /> : (
        <div className="overflow-x-auto rounded-xl border border-line">
          <table className="w-full min-w-[640px] text-left text-sm">
            <thead className="bg-bg text-xs font-semibold text-muted"><tr><th className="px-4 py-2.5">User</th><th className="px-4 py-2.5">Role</th><th className="px-4 py-2.5">Access</th><th className="w-px" /></tr></thead>
            <tbody>
              {q.data!.users.map((u) => (
                <tr key={u.id} className="border-t border-line align-top">
                  <td className="px-4 py-3"><div className="font-medium">{u.name}{u.id === me.user.id && <span className="ml-2 text-xs text-muted">(you)</span>}</div><div className="mt-0.5 flex gap-1">{u.totp_enabled && <Badge tone="ok">2FA</Badge>}{u.passkeys > 0 && <Badge tone="ok">{u.passkeys === 1 ? 'Passkey' : `${u.passkeys} passkeys`}</Badge>}{u.disabled && <Badge tone="bad">Disabled</Badge>}</div></td>
                  <td className="px-4 py-3"><Badge tone={u.role === 'admin' ? 'primary' : 'neutral'} className="capitalize">{u.role}</Badge></td>
                  <td className="px-4 py-3 text-[13px] text-muted">{u.role === 'admin' ? 'Everything' : u.grants.length === 0 ? 'No access yet' : u.grants.map((g) => `${g.drive}${g.path === '/' ? '' : g.path} (${g.level})`).join(', ')}</td>
                  <td className="whitespace-nowrap px-3 py-2">
                    {u.role !== 'admin' && <Button size="sm" variant="ghost" onClick={() => setAccess(u)}>Access</Button>}
                    <Button size="sm" variant="ghost" onClick={() => setReset(u)}>Reset password</Button>
                    {(u.totp_enabled || u.passkeys > 0) && <Button size="sm" variant="ghost" onClick={() => setReset2fa(u)}>Reset 2FA</Button>}
                    {u.id !== me.user.id && <Button size="sm" variant="ghost" onClick={() => patch(u.id, { role: u.role === 'admin' ? 'user' : 'admin' })}>{u.role === 'admin' ? 'Make user' : 'Make admin'}</Button>}
                    {u.id !== me.user.id && <Button size="sm" variant="ghost" onClick={() => patch(u.id, { disabled: !u.disabled })}>{u.disabled ? 'Enable' : 'Disable'}</Button>}
                    {u.id !== me.user.id && <Button size="sm" variant="ghost" className="text-danger" onClick={() => setDel(u)}>Delete</Button>}
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <AddUser open={add} onOpenChange={setAdd} onDone={refresh} />
      <AccessDialog user={access} onClose={() => setAccess(null)} onSaved={refresh} />
      <PromptDialog key={reset?.id ?? 0} open={!!reset} onOpenChange={(b) => !b && setReset(null)} title={`Reset password for ${reset?.name}`} label="New password (min 8 characters)" submit="Reset" onSubmit={async (v) => { await api.patch(`/users/${reset!.id}`, { password: v }); toast('Password reset', 'ok') }} />
      <ConfirmDialog open={!!reset2fa} onOpenChange={(b) => !b && setReset2fa(null)} danger confirm="Reset 2FA" title={`Reset two-factor authentication for ${reset2fa?.name}?`} body="Their authenticator app and all of their passkeys are removed, so the password alone signs in again, and unless it is your own account they are signed out everywhere. They can set up two-factor sign-in again from their account menu. Do this only when you are sure the request comes from them." onConfirm={async () => { await api.patch(`/users/${reset2fa!.id}`, { reset_totp: true }); toast('Two-factor authentication reset'); void refresh() }} />
      <ConfirmDialog open={!!del} onOpenChange={(b) => !b && setDel(null)} danger confirm="Delete user" title={`Delete ${del?.name}?`} body="Their sessions, tokens and grants are removed. Files are never touched." onConfirm={async () => { await api.del(`/users/${del!.id}`); void refresh() }} />
    </Card>
  )
}

function AddUser({ open, onOpenChange, onDone }: { open: boolean; onOpenChange: (b: boolean) => void; onDone: () => void }) {
  const [name, setName] = useState('')
  const [pw, setPw] = useState('')
  const [role, setRole] = useState('user')
  const m = useMutation({ mutationFn: () => api.post('/users', { name, password: pw, role }), onSuccess: () => { onOpenChange(false); setName(''); setPw(''); onDone(); toast('User created', 'ok') } })
  return (
    <Dialog open={open} onOpenChange={onOpenChange} title="Add user" footer={<><Button onClick={() => onOpenChange(false)}>Cancel</Button><Button variant="primary" loading={m.isPending} disabled={!name || pw.length < 8} onClick={() => m.mutate()}>Create user</Button></>}>
      <div className="flex flex-col gap-4 py-1">
        <Field label="Username" htmlFor="nu-n"><Input id="nu-n" autoFocus value={name} onChange={(e) => setName(e.target.value)} /></Field>
        <Field label="Password" htmlFor="nu-p" hint="At least 8 characters. They can change it later."><Input id="nu-p" type="password" autoComplete="new-password" value={pw} onChange={(e) => setPw(e.target.value)} /></Field>
        <Field label="Role" htmlFor="nu-r"><Select id="nu-r" value={role} onChange={(e) => setRole(e.target.value)}><option value="user">User — only sees folders you grant</option><option value="admin">Admin — full access and settings</option></Select></Field>
        <ErrorNote error={m.error} />
      </div>
    </Dialog>
  )
}

interface G { drive: string; path: string; level: Level }
function AccessDialog({ user, onClose, onSaved }: { user: UserRow | null; onClose: () => void; onSaved: () => void }) {
  const drives = ((useIndexStatus().data?.roots ?? []) as { name: string }[]).map((r) => r.name)
  const [rows, setRows] = useState<G[]>([])
  useEffect(() => { if (user) setRows(user.grants.map((g) => ({ ...g }))) }, [user])
  const m = useMutation({ mutationFn: () => api.put(`/users/${user!.id}/grants`, rows.filter((r) => r.drive)), onSuccess: () => { onSaved(); onClose(); toast('Access updated', 'ok') } })
  return (
    <Dialog open={!!user} onOpenChange={(b) => !b && onClose()} wide title={`Access for ${user?.name}`} description="Grants apply to a folder and everything below it. “None” hides a subfolder that would otherwise inherit access."
      footer={<><Button onClick={onClose}>Cancel</Button><Button variant="primary" loading={m.isPending} onClick={() => m.mutate()}>Save access</Button></>}>
      <div className="flex flex-col gap-3 py-1">
        {rows.length === 0 && <p className="rounded-lg bg-bg p-4 text-sm text-muted">No access yet. Add a folder below.</p>}
        {rows.map((r, i) => (
          <div key={i} className="grid grid-cols-[1fr_auto] items-end gap-2 sm:grid-cols-[150px_1fr_130px_auto]">
            <Field label="Drive" htmlFor={`g-d${i}`}><Select id={`g-d${i}`} value={r.drive} onChange={(e) => setRows(rows.map((x, j) => (j === i ? { ...x, drive: e.target.value } : x)))}>{drives.map((d) => <option key={d}>{d}</option>)}</Select></Field>
            <Field label="Folder" htmlFor={`g-p${i}`}><Input id={`g-p${i}`} placeholder="/ (whole drive)" value={r.path} onChange={(e) => setRows(rows.map((x, j) => (j === i ? { ...x, path: e.target.value } : x)))} /></Field>
            <Field label="Level" htmlFor={`g-l${i}`}><Select id={`g-l${i}`} value={r.level} onChange={(e) => setRows(rows.map((x, j) => (j === i ? { ...x, level: e.target.value as Level } : x)))}><option value="read">Read</option><option value="write">Read & write</option><option value="none">None</option></Select></Field>
            <button aria-label="Remove grant" onClick={() => setRows(rows.filter((_, j) => j !== i))} className="mb-1 flex h-8 w-8 items-center justify-center rounded-lg text-muted hover:bg-danger-soft hover:text-danger"><Trash2 className="h-4 w-4" /></button>
          </div>
        ))}
        <div><Button size="sm" icon={<Plus className="h-4 w-4" />} onClick={() => setRows([...rows, { drive: drives[0] ?? '', path: '/', level: 'read' }])}>Add folder</Button></div>
        <ErrorNote error={m.error} />
      </div>
    </Dialog>
  )
}
