import clsx from 'clsx'
import { Link, Navigate, useParams } from 'react-router-dom'
import { useMe } from '@/lib/hooks'
import { AuditTab } from './AuditTab'
import { IndexTab } from './IndexTab'
import { TokensTab } from './TokensTab'
import { UsersTab } from './UsersTab'
import { WebhooksTab } from './WebhooksTab'

const TABS = [['index', 'Index and AI'], ['webhooks', 'Webhooks'], ['api', 'API and MCP'], ['users', 'Users'], ['audit', 'Audit log']] as const

export function AdminPage() {
  const me = useMe().data!
  const { tab = 'index' } = useParams()
  if (me.user.role !== 'admin') return <Navigate to="/files" replace />
  return (
    <div className="mx-auto flex max-w-5xl flex-col gap-6 px-4 py-6 md:px-8">
      <div className="flex flex-wrap items-center gap-4">
        <h1 className="text-xl font-semibold tracking-tight">Admin</h1>
        <div role="tablist" aria-label="Admin sections" className="flex flex-wrap rounded-xl bg-surface-2 p-1">
          {TABS.map(([k, l]) => (
            <Link key={k} role="tab" aria-selected={tab === k} to={`/admin/${k}`} className={clsx('flex h-8 items-center rounded-lg px-4 text-[13px] font-semibold', tab === k ? 'bg-surface text-primary-ink shadow-sm' : 'text-muted hover:text-fg')}>{l}</Link>
          ))}
        </div>
      </div>
      {tab === 'index' && <IndexTab />}
      {tab === 'webhooks' && <WebhooksTab />}
      {tab === 'api' && <TokensTab />}
      {tab === 'users' && <UsersTab />}
      {tab === 'audit' && <AuditTab />}
    </div>
  )
}
