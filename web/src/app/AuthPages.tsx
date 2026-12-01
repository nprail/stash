import { useQuery } from '@tanstack/react-query'
import { Layers } from 'lucide-react'
import { useState, type FormEvent, type ReactNode } from 'react'
import { Navigate, useLocation, useNavigate } from 'react-router-dom'
import { Button, ErrorNote, Field, Input, Spinner } from '@/components/ui'
import { api, ApiError } from '@/lib/api'
import { queryClient } from '@/lib/queryClient'

function Shell({ title, subtitle, children }: { title: string; subtitle: string; children: ReactNode }) {
  return (
    <div className="flex min-h-full items-center justify-center bg-bg p-4">
      <div className="w-full max-w-sm">
        <div className="mb-6 flex flex-col items-center gap-3 text-center">
          <div className="flex h-12 w-12 items-center justify-center rounded-xl bg-primary"><Layers className="h-6 w-6 text-white" aria-hidden /></div>
          <div><h1 className="text-xl font-bold tracking-tight">{title}</h1><p className="mt-1 text-sm text-muted">{subtitle}</p></div>
        </div>
        <div className="rounded-2xl border border-line bg-surface p-6 shadow-sm">{children}</div>
      </div>
    </div>
  )
}

function useStatus() { return useQuery({ queryKey: ['auth-status'], queryFn: () => api.get<{ needs_setup: boolean }>('/auth/status') }) }

export function LoginPage() {
  const nav = useNavigate()
  const loc = useLocation()
  const status = useStatus()
  const [name, setName] = useState('')
  const [pw, setPw] = useState('')
  const [code, setCode] = useState('')
  const [needCode, setNeedCode] = useState(false)
  const [err, setErr] = useState<unknown>(null)
  const [busy, setBusy] = useState(false)
  if (status.isLoading) return <div className="flex h-full items-center justify-center"><Spinner /></div>
  if (status.data?.needs_setup) return <Navigate to="/setup" replace />
  const submit = async (e: FormEvent) => {
    e.preventDefault(); setBusy(true); setErr(null)
    try {
      await api.post('/auth/login', { name, password: pw, totp: code || undefined })
      await queryClient.invalidateQueries({ queryKey: ['me'] })
      nav((loc.state as { from?: string } | null)?.from ?? '/files', { replace: true })
    } catch (x) {
      if (x instanceof ApiError && x.code === 'totp_required') { setNeedCode(true); setErr(null) } else setErr(x)
    } finally { setBusy(false) }
  }
  return (
    <Shell title="Sign in to Stash" subtitle="Your files, on your hardware.">
      <form onSubmit={submit} className="flex flex-col gap-4">
        <Field label="Username" htmlFor="u"><Input id="u" autoFocus autoComplete="username" value={name} onChange={(e) => setName(e.target.value)} required /></Field>
        <Field label="Password" htmlFor="p"><Input id="p" type="password" autoComplete="current-password" value={pw} onChange={(e) => setPw(e.target.value)} required /></Field>
        {needCode && <Field label="Two-factor code" htmlFor="c" hint="From your authenticator app."><Input id="c" inputMode="numeric" autoComplete="one-time-code" autoFocus maxLength={6} value={code} onChange={(e) => setCode(e.target.value)} required /></Field>}
        <ErrorNote error={err} />
        <Button type="submit" variant="primary" size="lg" loading={busy}>Sign in</Button>
      </form>
    </Shell>
  )
}

export function SetupPage() {
  const nav = useNavigate()
  const status = useStatus()
  const [name, setName] = useState('admin')
  const [pw, setPw] = useState('')
  const [pw2, setPw2] = useState('')
  const [err, setErr] = useState<unknown>(null)
  const [busy, setBusy] = useState(false)
  if (status.isLoading) return <div className="flex h-full items-center justify-center"><Spinner /></div>
  if (status.data && !status.data.needs_setup) return <Navigate to="/login" replace />
  const submit = async (e: FormEvent) => {
    e.preventDefault()
    if (pw !== pw2) { setErr(new Error('Passwords do not match')); return }
    setBusy(true); setErr(null)
    try {
      await api.post('/auth/setup', { name, password: pw })
      await queryClient.invalidateQueries({ queryKey: ['me'] })
      nav('/files', { replace: true })
    } catch (x) { setErr(x) } finally { setBusy(false) }
  }
  return (
    <Shell title="Welcome to Stash" subtitle="Create the administrator account to get started.">
      <form onSubmit={submit} className="flex flex-col gap-4">
        <Field label="Admin username" htmlFor="u"><Input id="u" autoFocus value={name} onChange={(e) => setName(e.target.value)} required /></Field>
        <Field label="Password" htmlFor="p" hint="At least 8 characters."><Input id="p" type="password" autoComplete="new-password" minLength={8} value={pw} onChange={(e) => setPw(e.target.value)} required /></Field>
        <Field label="Confirm password" htmlFor="p2"><Input id="p2" type="password" autoComplete="new-password" value={pw2} onChange={(e) => setPw2(e.target.value)} required /></Field>
        <ErrorNote error={err} />
        <Button type="submit" variant="primary" size="lg" loading={busy}>Create account</Button>
      </form>
    </Shell>
  )
}
