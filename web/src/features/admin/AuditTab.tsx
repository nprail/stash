import { useQuery } from '@tanstack/react-query'
import { useState } from 'react'
import { Badge, Card, Select, Spinner } from '@/components/ui'
import { api } from '@/lib/api'
import { dateTime } from '@/lib/format'
import type { AuditRow } from '@/lib/types'

const GROUPS = [['', 'All activity'], ['login', 'Sign-ins'], ['share', 'Shares'], ['token', 'Tokens'], ['file', 'File changes'], ['user', 'Users'], ['webhook', 'Webhooks'], ['ask', 'Ask (AI)']]

export function AuditTab() {
  const [action, setAction] = useState('')
  const q = useQuery({ queryKey: ['audit', action], queryFn: () => api.get<{ items: AuditRow[] }>('/admin/audit', { limit: 200, action: action || undefined }), refetchInterval: 8000 })
  return (
    <Card className="flex flex-col gap-4 p-6">
      <div className="flex flex-wrap items-center gap-3"><h2 className="text-base font-semibold">Audit log</h2><Select aria-label="Filter activity" value={action} onChange={(e) => setAction(e.target.value)} className="ml-auto h-9 w-44 text-[13px]">{GROUPS.map(([v, l]) => <option key={v} value={v}>{l}</option>)}</Select></div>
      {q.isLoading ? <Spinner className="mx-auto my-8" /> : (
        <div className="overflow-x-auto rounded-xl border border-line">
          <table className="w-full min-w-[640px] text-left text-sm">
            <thead className="bg-bg text-xs font-semibold text-muted"><tr><th className="px-4 py-2.5">When</th><th className="px-4 py-2.5">Who</th><th className="px-4 py-2.5">Action</th><th className="px-4 py-2.5">Target</th><th className="px-4 py-2.5">From</th></tr></thead>
            <tbody>
              {q.data!.items.map((r) => (
                <tr key={r.id} className="border-t border-line align-top">
                  <td className="whitespace-nowrap px-4 py-2.5 text-[13px] text-muted">{dateTime(r.at)}</td>
                  <td className="px-4 py-2.5 text-[13px]">{r.user ?? '—'}</td>
                  <td className="px-4 py-2.5"><Badge tone={r.action.endsWith('failed') ? 'bad' : r.action.includes('delete') || r.action.includes('revoke') ? 'warn' : 'neutral'}>{r.action}</Badge></td>
                  <td className="max-w-[320px] truncate px-4 py-2.5 text-[13px] text-muted" title={`${r.target ?? ''} ${r.detail ?? ''}`}>{r.target}{r.detail ? ` · ${r.detail}` : ''}</td>
                  <td className="px-4 py-2.5 font-mono text-xs text-muted">{r.ip}</td>
                </tr>
              ))}
              {q.data!.items.length === 0 && <tr><td colSpan={5} className="px-4 py-8 text-center text-muted">Nothing logged yet.</td></tr>}
            </tbody>
          </table>
        </div>
      )}
    </Card>
  )
}
