import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { KeyRound } from 'lucide-react'
import { useState } from 'react'
import { ConfirmDialog, Dialog } from '@/components/dialog'
import { Badge, Button, Card, CopyButton, Empty, ErrorNote, Field, Input, Spinner } from '@/components/ui'
import { api } from '@/lib/api'
import { ago } from '@/lib/format'
import type { Token } from '@/lib/types'

export function TokensTab() {
  const qc = useQueryClient()
  const q = useQuery({ queryKey: ['tokens'], queryFn: () => api.get<{ items: Token[] }>('/tokens', { all: 1 }) })
  const [add, setAdd] = useState(false)
  const [created, setCreated] = useState<string | null>(null)
  const [revoke, setRevoke] = useState<Token | null>(null)
  const items = q.data?.items ?? []
  const mcp = `${location.origin}/mcp`
  return (
    <div className="flex flex-col gap-6">
      <Card className="flex flex-col gap-4 p-6">
        <div className="flex items-center"><h2 className="text-base font-semibold">API and MCP tokens</h2><Button className="ml-auto" size="sm" variant="primary" onClick={() => setAdd(true)}>New token</Button></div>
        {q.isLoading ? <Spinner className="mx-auto my-8" /> : items.length === 0 ? <Empty icon={<KeyRound className="h-6 w-6" />} title="No tokens yet">Create a token to give scripts or AI agents scoped access.</Empty> : (
          <div className="overflow-x-auto rounded-xl border border-line">
            <table className="w-full min-w-[560px] text-left text-sm">
              <thead className="bg-bg text-xs font-semibold text-muted"><tr><th className="px-4 py-2.5">Name</th><th className="px-4 py-2.5">Scope</th><th className="px-4 py-2.5">Limited to</th><th className="px-4 py-2.5">Last used</th><th className="w-px" /></tr></thead>
              <tbody>
                {items.map((t) => (
                  <tr key={t.id} className="border-t border-line">
                    <td className="px-4 py-3"><div className="font-medium">{t.name}</div><div className="font-mono text-xs text-muted">{t.prefix}… · {t.owner}</div></td>
                    <td className="px-4 py-3"><div className="flex gap-1">{t.scopes.map((s) => <Badge key={s} tone={s === 'write' ? 'warn' : 'primary'} className="capitalize">{s}</Badge>)}</div></td>
                    <td className="px-4 py-3 text-[13px] text-muted">{t.path_prefixes.length ? t.path_prefixes.join(', ') : 'Everything the owner can access'}</td>
                    <td className="px-4 py-3 text-[13px] text-muted">{t.last_used_at ? ago(t.last_used_at) : 'Never'}</td>
                    <td className="px-3"><Button size="sm" variant="ghost" className="text-danger" onClick={() => setRevoke(t)}>Revoke</Button></td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        )}
        <div className="rounded-xl bg-bg p-4">
          <div className="mb-1.5 text-xs font-semibold text-muted">MCP endpoint · paste into Claude or any MCP client</div>
          <div className="flex items-center gap-2"><code className="min-w-0 flex-1 truncate font-mono text-sm" data-testid="mcp-url">{mcp}</code><CopyButton text={mcp} /></div>
          <details className="mt-3 text-sm"><summary className="cursor-pointer text-muted hover:text-fg">Connection examples</summary>
            <pre className="mt-2 overflow-x-auto rounded-lg bg-surface-2 p-3 font-mono text-xs leading-relaxed">{`# Claude Code (HTTP)
claude mcp add --transport http stash ${mcp} \\
  --header "Authorization: Bearer <token>"

# Any client that spawns a process (stdio, read-only)
stash mcp --prefix /NAS/Documents

# REST
curl -H "Authorization: Bearer <token>" \\
  "${location.origin}/api/v1/search?q=invoice"`}</pre>
            <a className="mt-2 inline-block text-primary underline" href="/api/docs" target="_blank" rel="noreferrer">Open the API reference</a></details>
        </div>
      </Card>
      <NewToken open={add} onOpenChange={setAdd} onCreated={(t) => { setCreated(t); void qc.invalidateQueries({ queryKey: ['tokens'] }) }} />
      <Dialog open={!!created} onOpenChange={() => setCreated(null)} title="Token created" description="Copy it now — for your security it won’t be shown again." footer={<Button variant="primary" onClick={() => setCreated(null)}>Done</Button>}>
        <div className="flex items-center gap-2"><code className="min-w-0 flex-1 break-all rounded-lg bg-surface-2 px-3 py-2.5 font-mono text-xs" data-testid="new-token">{created}</code><CopyButton text={created ?? ''} /></div>
      </Dialog>
      <ConfirmDialog open={!!revoke} onOpenChange={(b) => !b && setRevoke(null)} danger confirm="Revoke token" title="Revoke this token?" body={`“${revoke?.name}” will stop working immediately.`} onConfirm={async () => { await api.del(`/tokens/${revoke!.id}`); await qc.invalidateQueries({ queryKey: ['tokens'] }) }} />
    </div>
  )
}

function NewToken({ open, onOpenChange, onCreated }: { open: boolean; onOpenChange: (b: boolean) => void; onCreated: (t: string) => void }) {
  const [name, setName] = useState('')
  const [write, setWrite] = useState(false)
  const [paths, setPaths] = useState('')
  const m = useMutation({
    mutationFn: () => api.post<{ token: string }>('/tokens', { name, scopes: write ? ['read', 'write'] : ['read'], path_prefixes: paths.split(/[\n,]/).map((s) => s.trim()).filter(Boolean) }),
    onSuccess: (r) => { onOpenChange(false); setName(''); setPaths(''); setWrite(false); onCreated(r.token) },
  })
  return (
    <Dialog open={open} onOpenChange={onOpenChange} title="New token" footer={<><Button onClick={() => onOpenChange(false)}>Cancel</Button><Button variant="primary" loading={m.isPending} disabled={!name.trim()} onClick={() => m.mutate()}>Create token</Button></>}>
      <div className="flex flex-col gap-4 py-1">
        <Field label="Name" htmlFor="tk-n"><Input id="tk-n" autoFocus placeholder="Claude (MCP)" value={name} onChange={(e) => setName(e.target.value)} /></Field>
        <fieldset className="flex flex-col gap-2"><legend className="mb-1 text-xs font-semibold text-muted">Scope</legend>
          <label className="flex items-center gap-2 text-sm"><input type="checkbox" checked disabled className="h-4 w-4" />Read — browse, search, read files</label>
          <label className="flex items-center gap-2 text-sm"><input type="checkbox" checked={write} onChange={(e) => setWrite(e.target.checked)} className="h-4 w-4" />Write — upload, modify, delete, create share links</label></fieldset>
        <Field label="Limit to folders (optional)" htmlFor="tk-p" hint="One virtual path per line, e.g. /NAS/Documents. Empty = everything you can access."><textarea id="tk-p" rows={3} className="w-full rounded-lg border border-line-strong bg-surface px-3 py-2 font-mono text-sm" value={paths} onChange={(e) => setPaths(e.target.value)} placeholder="/NAS/Documents" /></Field>
        <ErrorNote error={m.error} />
      </div>
    </Dialog>
  )
}
