import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect, useState } from 'react'
import { Badge, Button, Card, ErrorNote, Field, Input, Progress, Select, Spinner, Toggle } from '@/components/ui'
import { api } from '@/lib/api'
import { ago, bytes, duration, num } from '@/lib/format'
import { useIndexStatus } from '@/lib/hooks'
import { toast } from '@/lib/store'
import type { SettingsRes } from '@/lib/types'

const PROVIDERS = [['none', 'None (Ask is off)'], ['ollama', 'Ollama'], ['openai_compat', 'OpenAI-compatible endpoint'], ['anthropic', 'Anthropic API']]
const STATE_LABEL: Record<string, string> = { running: 'Running', idle: 'Up to date', paused: 'Paused', throttled: 'Throttled (system busy)' }

export function IndexTab() {
  const qc = useQueryClient()
  const st = useIndexStatus()
  const set = useQuery({ queryKey: ['settings'], queryFn: () => api.get<SettingsRes>('/admin/settings') })
  const d = st.data
  const ctl = useMutation({ mutationFn: (a: string) => api.post<{ queued?: number }>(`/index/${a}`), onSuccess: (r, a) => { toast(a === 'pause' ? 'Indexing paused' : a === 'resume' ? 'Indexing resumed' : a === 'rescan' ? 'Scan started' : `Queued ${r.queued ?? 0} files`, 'ok'); void qc.invalidateQueries({ queryKey: ['index-status'] }) }, onError: (e) => toast((e as Error).message, 'error') })

  const [f, setF] = useState({ provider: 'none', endpoint: '', model: '', apiKey: '', local_only: true, semantic: true, gov: true, threshold: '2' })
  useEffect(() => {
    if (!set.data) return
    const s = set.data
    setF({ provider: s.ai.provider, endpoint: s.ai.endpoint ?? '', model: s.ai.model ?? '', apiKey: '', local_only: s.ai.local_only, semantic: s.semantic, gov: s.load_threshold > 0, threshold: String(s.load_threshold || 2) })
  }, [set.data])
  const save = useMutation({
    mutationFn: () => api.put('/admin/settings', { provider: f.provider, endpoint: f.endpoint, model: f.model, api_key: f.apiKey || undefined, local_only: f.local_only, semantic: f.semantic, load_threshold: f.gov ? Number(f.threshold) || 2 : 0 }),
    onSuccess: () => { toast('Settings saved', 'ok'); setF((x) => ({ ...x, apiKey: '' })); void qc.invalidateQueries({ queryKey: ['settings'] }); void qc.invalidateQueries({ queryKey: ['me'] }) },
  })
  if (!d || !set.data) return <div className="flex justify-center py-16"><Spinner /></div>
  const status = set.data.status
  const stats = [['Files indexed', num(d.files)], ['Chunks embedded', `${num(d.embedded)}${d.chunks !== d.embedded ? ` / ${num(d.chunks)}` : ''}`], ['Queue', num(d.queue)], ['Index size', bytes(d.index_size_bytes ?? 0)]]
  const needsEndpoint = f.provider === 'openai_compat'
  return (
    <div className="flex flex-col gap-6">
      <Card className="flex flex-col gap-5 p-6">
        <div className="flex flex-wrap items-center gap-3">
          <h2 className="text-base font-semibold">Index status</h2>
          <Badge tone={d.state === 'running' ? 'primary' : d.state === 'idle' ? 'ok' : 'warn'}>{STATE_LABEL[d.state] ?? d.state} · {d.threads} {d.threads === 1 ? 'thread' : 'threads'}</Badge>
          {d.scanning && <Badge tone="primary">Scanning… {num(d.scan_files_seen)} files</Badge>}
          <div className="ml-auto flex gap-2">
            {d.state === 'paused' ? <Button size="sm" onClick={() => ctl.mutate('resume')}>Resume</Button> : <Button size="sm" onClick={() => ctl.mutate('pause')}>Pause</Button>}
            <Button size="sm" onClick={() => ctl.mutate('rescan')} disabled={d.scanning}>Rescan now</Button>
            <Button size="sm" variant="ghost" onClick={() => ctl.mutate('reindex')}>Re-index all</Button>
          </div>
        </div>
        <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
          {stats.map(([k, v]) => (<div key={k} className="rounded-xl bg-bg p-4"><div className="text-xs text-muted">{k}</div><div className="mt-1 text-xl font-bold tracking-tight">{v}</div></div>))}
        </div>
        <div className="flex flex-col gap-2">
          <div className="flex flex-wrap justify-between gap-2 text-[13px]"><span className="font-medium">Embedding chunks</span>
            <span className="text-muted">{Math.round(d.progress * 100)}%{d.eta_secs != null ? ` · about ${duration(d.eta_secs)} left` : ''}{d.chunks_per_sec > 0 ? ` at ${d.chunks_per_sec.toFixed(1)} chunks/s` : ''}</span></div>
          <Progress value={d.progress} tone="teal" />
          <div className="text-xs text-muted">Last full scan {ago(d.last_scan)} ({d.last_scan_ms} ms) · {num(d.dirs)} folders · system load {d.load?.toFixed?.(1)} · {num(d.vectors_in_memory)} vectors in memory{d.failed ? ` · ${d.failed} files couldn’t be read` : ''}</div>
        </div>
      </Card>

      <Card className="flex flex-col gap-5 p-6">
        <h2 className="text-base font-semibold">Search and AI</h2>
        <div className="flex items-center gap-3"><Toggle label="Semantic search" checked={f.semantic} onChange={(b) => setF({ ...f, semantic: b })} /><div><div className="text-sm font-medium">Semantic search</div><div className="text-xs text-muted">Embed document chunks so queries match fuzzy wording. Off = filename and keyword search only.</div></div></div>
        <div className="grid gap-4 sm:grid-cols-2">
          <Field label="Embedding model" htmlFor="a-model" hint={modelHint(d.model)}>
            <Select id="a-model" value="builtin" disabled><option value="builtin">{d.model?.name} · {d.model?.dim} dims{d.model?.kind === 'builtin' ? ' (fallback)' : ''}</option></Select>
          </Field>
          <Field label="Answer provider (Ask)" htmlFor="a-llm">
            <Select id="a-llm" value={f.provider} onChange={(e) => setF({ ...f, provider: e.target.value })}>{PROVIDERS.map(([v, l]) => <option key={v} value={v}>{l}</option>)}</Select>
          </Field>
          {f.provider !== 'none' && (<>
            <Field label={needsEndpoint ? 'Endpoint URL' : 'Endpoint URL (optional)'} htmlFor="a-ep" hint={f.provider === 'ollama' ? 'Default http://localhost:11434' : f.provider === 'anthropic' ? 'Default https://api.anthropic.com' : 'e.g. http://localhost:8000 (the /v1 path is added for you)'}>
              <Input id="a-ep" value={f.endpoint} onChange={(e) => setF({ ...f, endpoint: e.target.value })} placeholder={f.provider === 'ollama' ? 'http://localhost:11434' : ''} />
            </Field>
            <Field label="Model" htmlFor="a-m"><Input id="a-m" value={f.model} onChange={(e) => setF({ ...f, model: e.target.value })} placeholder={f.provider === 'ollama' ? 'llama3.2' : f.provider === 'anthropic' ? 'claude-haiku-5-5' : 'model name'} /></Field>
            {f.provider !== 'ollama' && <Field label="API key" htmlFor="a-k" hint={set.data.ai.has_api_key ? 'A key is saved. Leave blank to keep it.' : undefined}><Input id="a-k" type="password" autoComplete="off" value={f.apiKey} onChange={(e) => setF({ ...f, apiKey: e.target.value })} placeholder={set.data.ai.has_api_key ? '••••••••••••' : ''} /></Field>}
          </>)}
        </div>
        {f.provider !== 'none' && (
          <div className="flex items-start gap-3 rounded-xl bg-bg p-4">
            <Toggle label="Local-only mode" checked={f.local_only} onChange={(b) => setF({ ...f, local_only: b })} />
            <div className="text-sm"><div className="font-medium">Local-only mode</div><div className="text-xs text-muted">Hard-blocks any provider that isn’t on this machine or your LAN, so file contents can never leave your network.</div>
              <div className="mt-2">{status.blocked ? <Badge tone="bad">Blocked by local-only mode</Badge> : status.enabled ? <Badge tone={status.leaves_network ? 'warn' : 'ok'}>{status.leaves_network ? `Sends excerpts to ${status.endpoint_host}` : `Ask is on · ${status.model} on your network`}</Badge> : null}</div></div>
          </div>
        )}
        <div className="flex flex-wrap items-center gap-3 border-t border-line pt-4">
          <Toggle label="Pause when busy" checked={f.gov} onChange={(b) => setF({ ...f, gov: b })} />
          <label className="flex items-center gap-2 text-sm">Pause indexing when system load is above
            <Input aria-label="Load threshold" className="h-8 w-16 text-center" disabled={!f.gov} inputMode="decimal" value={f.threshold} onChange={(e) => setF({ ...f, threshold: e.target.value.replace(/[^\d.]/g, '') })} /></label>
          <span className="text-xs text-muted">(now {d.load?.toFixed?.(1)})</span>
        </div>
        <ErrorNote error={save.error} />
        <div><Button variant="primary" loading={save.isPending} onClick={() => save.mutate()}>Save changes</Button></div>
      </Card>
    </div>
  )
}

function modelHint(m: { state?: string; kind?: string; configured?: string; download_done?: number; download_total?: number } | undefined): string {
  if (!m) return ''
  if (m.state === 'downloading') {
    const pct = m.download_total ? Math.round(((m.download_done ?? 0) / m.download_total) * 100) : 0
    return `Downloading ${m.configured} (${pct}%) — using the built-in fallback until it finishes. Runs on this machine’s CPU.`
  }
  if (m.state === 'error') return `Couldn’t load ${m.configured}; using the built-in keyword-style fallback. Set [index] model in stash.toml, or place model.onnx and tokenizer.json in <config>/models/${m.configured}/.`
  if (m.kind === 'builtin') return 'Using the built-in fallback embedder (no synonyms). Set [index] model = "bge-small-en-v1.5" to enable the neural model.'
  return 'Runs on this machine’s CPU; no document text leaves it. Change with [index] model in stash.toml.'
}
