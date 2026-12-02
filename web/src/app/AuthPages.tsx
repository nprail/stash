import { useQuery } from '@tanstack/react-query'
import { KeyRound, Layers } from 'lucide-react'
import { useState, type FormEvent, type ReactNode } from 'react'
import { Navigate, useLocation, useNavigate } from 'react-router-dom'
import { Button, ErrorNote, Field, Input, Spinner } from '@/components/ui'
import { api, ApiError } from '@/lib/api'
import { useMe } from '@/lib/hooks'
import { passkeysSupported, passkeysUsable, signInWithPasskey } from '@/lib/passkeys'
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
  const [second, setSecond] = useState<{ ticket?: string; totp: boolean; passkey: boolean } | null>(null)
  const [err, setErr] = useState<unknown>(null)
  const [busy, setBusy] = useState(false)
  if (status.isLoading) return <div className="flex h-full items-center justify-center"><Spinner /></div>
  if (status.data?.needs_setup) return <Navigate to="/setup" replace />
  const done = async () => {
    await queryClient.invalidateQueries({ queryKey: ['me'] })
    nav((loc.state as { from?: string } | null)?.from ?? '/files', { replace: true })
  }
  const submit = async (e: FormEvent) => {
    e.preventDefault(); setBusy(true); setErr(null)
    try {
      await api.post('/auth/login', { name, password: pw, totp: code || undefined })
      await done()
    } catch (x) {
      if (x instanceof ApiError && (x.code === 'totp_required' || x.code === 'second_factor_required')) {
        setNeedCode(x.data.totp !== false); setSecond({ ticket: x.data.ticket as string | undefined, totp: x.data.totp !== false, passkey: x.data.passkey === true }); setErr(null)
      } else setErr(x)
    } finally { setBusy(false) }
  }
  const passkey = async (ticket?: string) => {
    setBusy(true); setErr(null)
    try { await signInWithPasskey(ticket); await done() } catch (x) { setErr(x) } finally { setBusy(false) }
  }
  const canPasskey = passkeysUsable()
  const passkeyOnly = second?.passkey && !second.totp
  return (
    <Shell title="Sign in to Stash" subtitle="Your files, on your hardware.">
      <form onSubmit={submit} className="flex flex-col gap-4">
        <Field label="Username" htmlFor="u"><Input id="u" autoFocus autoComplete="username" value={name} onChange={(e) => setName(e.target.value)} required /></Field>
        <Field label="Password" htmlFor="p"><Input id="p" type="password" autoComplete="current-password" value={pw} onChange={(e) => setPw(e.target.value)} required /></Field>
        {needCode && <Field label="Two-factor code" htmlFor="c" hint={second?.passkey ? 'From your authenticator app, or use your passkey below.' : 'From your authenticator app.'}><Input id="c" inputMode="numeric" autoComplete="one-time-code" autoFocus maxLength={6} value={code} onChange={(e) => setCode(e.target.value)} required={!second?.passkey} /></Field>}
        {second?.passkey && !canPasskey && <p className="text-sm text-muted">This account uses a passkey as its second step, but passkeys only work over HTTPS (or on localhost). Open Stash at its https:// address{second.totp ? ' or use your authenticator code' : ''}.</p>}
        <ErrorNote error={err} />
        {!passkeyOnly && <Button type="submit" variant="primary" size="lg" loading={busy}>Sign in</Button>}
        {second?.passkey && canPasskey && <Button type="button" variant={passkeyOnly ? 'primary' : 'secondary'} size="lg" loading={busy} onClick={() => void passkey(second.ticket)}><KeyRound className="h-4 w-4" aria-hidden />Use your passkey</Button>}
        {!second && canPasskey && (
          <>
            <div className="flex items-center gap-3 text-xs text-muted"><span className="h-px flex-1 bg-line" />or<span className="h-px flex-1 bg-line" /></div>
            <Button type="button" variant="secondary" size="lg" loading={busy} onClick={() => void passkey()}><KeyRound className="h-4 w-4" aria-hidden />Sign in with a passkey</Button>
          </>
        )}
        {!second && passkeysSupported() && !canPasskey && <p className="text-center text-xs text-muted">Passkeys need an https:// address.</p>}
      </form>
    </Shell>
  )
}

/// Opened by the iOS app in a secure browser sheet. After signing in here (passkey, password, any second factor),
/// one tap hands the app a one-time code via the `stash://` link; the app redeems it with its PKCE verifier.
export function AppSignInPage() {
  const loc = useLocation()
  const me = useMe()
  const challenge = new URLSearchParams(loc.search).get('challenge') ?? ''
  const [err, setErr] = useState<unknown>(null)
  const [busy, setBusy] = useState(false)
  const [done, setDone] = useState(false)
  if (me.isLoading) return <div className="flex h-full items-center justify-center"><Spinner /></div>
  if (me.isError) return <Navigate to="/login" state={{ from: loc.pathname + loc.search }} replace />
  const valid = /^[A-Za-z0-9_-]{43}$/.test(challenge)
  const go = async () => {
    setBusy(true); setErr(null)
    try {
      const r = await api.post<{ code: string }>('/auth/app-code', { challenge })
      setDone(true)
      location.href = `stash://auth?code=${encodeURIComponent(r.code)}`
    } catch (x) { setErr(x) } finally { setBusy(false) }
  }
  return (
    <Shell title="Sign in to the Stash app" subtitle={valid ? `Signed in as ${me.data!.user.name}` : 'This link is not valid.'}>
      {valid ? (
        <div className="flex flex-col gap-4">
          <p className="text-sm text-muted">The Stash app on your device is asking to use your account. Only continue if you just opened it yourself.</p>
          <ErrorNote error={err} />
          <Button variant="primary" size="lg" loading={busy} onClick={go}>{done ? 'Return to the app' : 'Continue to the app'}</Button>
          <Button variant="ghost" onClick={async () => { await api.post('/auth/logout').catch(() => undefined); queryClient.clear(); location.reload() }}>Use a different account</Button>
        </div>
      ) : <p className="text-sm text-muted">Open this page from the Stash app.</p>}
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
