import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { ConfirmDialog, Dialog } from '@/components/dialog'
import { Badge, Button, Card, CopyButton, Empty, ErrorNote, Field, Input, Spinner } from '@/components/ui'
import { api } from '@/lib/api'
import { ago, dateTime } from '@/lib/format'
import { toast } from '@/lib/store'
import type { Delivery, Hook } from '@/lib/types'
import { Webhook } from 'lucide-react'

const EVENTS = ['file.created', 'file.updated', 'file.moved', 'file.deleted', 'share.created', 'share.accessed', 'index.completed']
const TONE = { healthy: 'ok', failing: 'bad', pending: 'warn', none: 'neutral' } as const
const LABEL = { healthy: 'Healthy', failing: 'Failing', pending: 'Pending', none: 'No deliveries' } as const

export function WebhooksTab() {
  const qc = useQueryClient()
  const q = useQuery({ queryKey: ['hooks'], queryFn: () => api.get<{ items: Hook[] }>('/webhooks'), refetchInterval: 5000 })
  const [add, setAdd] = useState(false)
  const [log, setLog] = useState<Hook | null>(null)
  const [del, setDel] = useState<Hook | null>(null)
  const [secret, setSecret] = useState<string | null>(null)
  const refresh = () => qc.invalidateQueries({ queryKey: ['hooks'] })
  const items = q.data?.items ?? []
  return (
    <Card className="flex flex-col gap-4 p-6">
      <div className="flex items-center"><h2 className="text-base font-semibold">Webhooks</h2><Button className="ml-auto" size="sm" variant="primary" onClick={() => setAdd(true)}>Add webhook</Button></div>
      <p className="-mt-2 text-sm text-muted">Stash POSTs signed JSON to your endpoint when files change, including changes made outside Stash (scripts, sync tools).</p>
      {q.isLoading ? <Spinner className="mx-auto my-8" /> : items.length === 0 ? <Empty icon={<Webhook className="h-6 w-6" />} title="No webhooks yet">Add one to trigger automations when files arrive.</Empty> : (
        <div className="overflow-x-auto rounded-xl border border-line">
          <table className="w-full min-w-[640px] text-left text-sm">
            <thead className="bg-bg text-xs font-semibold text-muted"><tr><th className="px-4 py-2.5">Endpoint</th><th className="px-4 py-2.5">Events and filter</th><th className="px-4 py-2.5">Last delivery</th><th className="px-4 py-2.5 text-right">Status</th><th className="w-px" /></tr></thead>
            <tbody>
              {items.map((h) => (
                <tr key={h.id} className="border-t border-line align-top">
                  <td className="max-w-[260px] truncate px-4 py-3 font-mono text-[13px]" title={h.url}>{h.url}</td>
                  <td className="px-4 py-3 text-[13px] text-muted">{h.events.length ? h.events.join(', ') : 'all events'}{h.path_prefix ? ` · ${h.path_prefix}` : ''}{h.glob ? ` · ${h.glob}` : ''}</td>
                  <td className="px-4 py-3 text-[13px] text-muted">{h.status === 'failing' && h.failed_24h ? `${h.failed_24h} failed ${h.failed_24h === 1 ? 'try' : 'tries'}` : h.last_delivery_at ? ago(h.last_delivery_at) : '—'}</td>
                  <td className="px-4 py-3 text-right"><Badge tone={h.enabled ? TONE[h.status] : 'neutral'}>{h.enabled ? LABEL[h.status] : 'Disabled'}</Badge></td>
                  <td className="whitespace-nowrap px-3 py-2">
                    <Button size="sm" variant="ghost" onClick={() => setLog(h)}>Log</Button>
                    <Button size="sm" variant="ghost" onClick={async () => { await api.post(`/webhooks/${h.id}/test`); toast('Ping queued'); setTimeout(refresh, 1500) }}>Test</Button>
                    <Button size="sm" variant="ghost" onClick={async () => { await api.patch(`/webhooks/${h.id}`, { enabled: !h.enabled }); void refresh() }}>{h.enabled ? 'Disable' : 'Enable'}</Button>
                    <Button size="sm" variant="ghost" className="text-danger" onClick={() => setDel(h)}>Delete</Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <AddHook open={add} onOpenChange={setAdd} onCreated={(s) => { setSecret(s); void refresh() }} />
      <Dialog open={!!secret} onOpenChange={() => setSecret(null)} title="Webhook created" description="Use this secret to verify the X-Stash-Signature header (HMAC-SHA256 of the body). It won’t be shown again."
        footer={<Button variant="primary" onClick={() => setSecret(null)}>Done</Button>}>
        <div className="flex items-center gap-2"><code className="min-w-0 flex-1 break-all rounded-lg bg-surface-2 px-3 py-2.5 font-mono text-xs">{secret}</code><CopyButton text={secret ?? ''} /></div>
      </Dialog>
      <DeliveryLog hook={log} onClose={() => setLog(null)} />
      <ConfirmDialog open={!!del} onOpenChange={(b) => !b && setDel(null)} danger confirm="Delete webhook" title="Delete this webhook?" body={`Stash will stop sending events to ${del?.url}. The delivery log is deleted too.`} onConfirm={async () => { await api.del(`/webhooks/${del!.id}`); void refresh() }} />
    </Card>
  )
}

function AddHook({ open, onOpenChange, onCreated }: { open: boolean; onOpenChange: (b: boolean) => void; onCreated: (secret: string) => void }) {
  const [url, setUrl] = useState('')
  const [events, setEvents] = useState<string[]>(['file.created'])
  const [prefix, setPrefix] = useState('')
  const [glob, setGlob] = useState('')
  const m = useMutation({ mutationFn: () => api.post<{ secret: string }>('/webhooks', { url, events, path_prefix: prefix || undefined, glob: glob || undefined }), onSuccess: (r) => { onOpenChange(false); setUrl(''); setPrefix(''); setGlob(''); onCreated(r.secret) } })
  return (
    <Dialog open={open} onOpenChange={onOpenChange} title="Add webhook" wide footer={<><Button onClick={() => onOpenChange(false)}>Cancel</Button><Button variant="primary" loading={m.isPending} disabled={!url} onClick={() => m.mutate()}>Add webhook</Button></>}>
      <div className="flex flex-col gap-4 py-1">
        <Field label="Endpoint URL" htmlFor="wh-url"><Input id="wh-url" type="url" placeholder="https://n8n.example.com/webhook/stash" value={url} onChange={(e) => setUrl(e.target.value)} autoFocus /></Field>
        <fieldset><legend className="mb-2 text-xs font-semibold text-muted">Events <span className="font-normal">(none selected = all)</span></legend>
          <div className="grid gap-2 sm:grid-cols-2">{EVENTS.map((ev) => (<label key={ev} className="flex items-center gap-2 text-sm"><input type="checkbox" className="h-4 w-4" checked={events.includes(ev)} onChange={(e) => setEvents((s) => (e.target.checked ? [...s, ev] : s.filter((x) => x !== ev)))} /><code className="text-[13px]">{ev}</code></label>))}</div></fieldset>
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label="Path prefix (optional)" htmlFor="wh-p" hint="Only events under this path, e.g. /NAS/Scans"><Input id="wh-p" placeholder="/NAS/Scans" value={prefix} onChange={(e) => setPrefix(e.target.value)} /></Field>
          <Field label="Glob (optional)" htmlFor="wh-g" hint="Matched against the full path, e.g. **/*.pdf"><Input id="wh-g" placeholder="**/*.pdf" value={glob} onChange={(e) => setGlob(e.target.value)} /></Field>
        </div>
        <ErrorNote error={m.error} />
      </div>
    </Dialog>
  )
}

function DeliveryLog({ hook, onClose }: { hook: Hook | null; onClose: () => void }) {
  const qc = useQueryClient()
  const q = useQuery({ queryKey: ['deliveries', hook?.id], enabled: !!hook, queryFn: () => api.get<{ items: Delivery[] }>(`/webhooks/${hook!.id}/deliveries`, { limit: 50 }), refetchInterval: 4000 })
  return (
    <Dialog open={!!hook} onOpenChange={(b) => !b && onClose()} title="Delivery log" description={hook?.url} wide="xl">
      {q.isLoading ? <Spinner className="mx-auto my-8" /> : (q.data?.items.length ?? 0) === 0 ? <Empty title="No deliveries yet" /> : (
        <table className="w-full text-left text-sm">
          <thead className="text-xs font-semibold text-muted"><tr><th className="py-2 pr-3">When</th><th className="pr-3">Event</th><th className="pr-3">Path</th><th className="pr-3">Result</th><th /></tr></thead>
          <tbody>
            {q.data!.items.map((d) => {
              const p = d.payload as { path?: string } | null
              return (
                <tr key={d.id} className="border-t border-line align-top">
                  <td className="whitespace-nowrap py-2 pr-3 text-[13px] text-muted">{dateTime(d.at)}</td>
                  <td className="pr-3"><code className="text-xs">{d.event}</code></td>
                  <td className="max-w-[220px] truncate pr-3 text-[13px] text-muted" title={p?.path}>{p?.path || '—'}</td>
                  <td className="pr-3"><Badge tone={d.status === 'delivered' ? 'ok' : d.status === 'failed' ? 'bad' : 'warn'}>{d.status === 'pending' && d.attempts > 0 ? `Retrying (${d.attempts})` : d.status}</Badge>
                    {d.response_code ? <span className="ml-2 text-xs text-muted">HTTP {d.response_code}</span> : null}{d.last_error && d.status !== 'delivered' ? <div className="mt-1 text-xs text-danger">{d.last_error}</div> : null}</td>
                  <td className="text-right">{d.status !== 'delivered' && <Button size="sm" variant="ghost" onClick={async () => { await api.post(`/webhooks/deliveries/${d.id}/retry`); void qc.invalidateQueries({ queryKey: ['deliveries'] }) }}>Retry</Button>}</td>
                </tr>
              )
            })}
          </tbody>
        </table>
      )}
    </Dialog>
  )
}
