import QRCode from 'qrcode'
import { useEffect, useState } from 'react'
import { Dialog } from '@/components/dialog'
import { Badge, Button, ErrorNote, Field, Input } from '@/components/ui'
import { api } from '@/lib/api'
import { useMe } from '@/lib/hooks'
import { queryClient } from '@/lib/queryClient'
import { toast } from '@/lib/store'

const SHORTCUTS: [string, string][] = [
  ['/', 'Focus search'], ['↑ ↓', 'Move selection'], ['Space', 'Select / deselect'], ['Enter', 'Open'], ['P', 'Preview'], ['⌘/Ctrl + A', 'Select all'],
  ['Shift + N', 'New folder'], ['F2', 'Rename'], ['Delete', 'Move to trash'], ['Esc', 'Clear selection / close'], ['?', 'This help'],
]

export function ShortcutsDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (b: boolean) => void }) {
  return (
    <Dialog open={open} onOpenChange={onOpenChange} title="Keyboard shortcuts">
      <dl className="grid grid-cols-[auto_1fr] items-center gap-x-6 gap-y-2.5 py-2 text-sm">
        {SHORTCUTS.map(([k, d]) => (<div key={k} className="contents"><dt><kbd>{k}</kbd></dt><dd className="text-fg-2">{d}</dd></div>))}
      </dl>
    </Dialog>
  )
}

export function AccountDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (b: boolean) => void }) {
  const me = useMe().data
  const [cur, setCur] = useState('')
  const [next, setNext] = useState('')
  const [err, setErr] = useState<unknown>(null)
  const [busy, setBusy] = useState(false)
  const [totp, setTotp] = useState<{ secret: string; qr: string } | null>(null)
  const [code, setCode] = useState('')
  const [pw2, setPw2] = useState('')
  const [err2, setErr2] = useState<unknown>(null)
  useEffect(() => { if (!open) { setCur(''); setNext(''); setErr(null); setTotp(null); setCode(''); setPw2(''); setErr2(null) } }, [open])
  if (!me) return null
  const startTotp = async () => {
    try {
      const r = await api.post<{ secret: string; uri: string }>('/auth/totp/setup')
      setTotp({ secret: r.secret, qr: await QRCode.toDataURL(r.uri, { width: 180, margin: 1 }) })
    } catch (e) { setErr2(e) }
  }
  return (
    <Dialog open={open} onOpenChange={onOpenChange} title="Account & security" description={`Signed in as ${me.user.name}`} wide>
      <div className="flex flex-col gap-8 py-2">
        <form className="flex flex-col gap-3" onSubmit={async (e) => {
          e.preventDefault(); setBusy(true); setErr(null)
          try { await api.post('/auth/password', { current: cur, new: next }); toast('Password changed', 'ok'); setCur(''); setNext('') } catch (x) { setErr(x) } finally { setBusy(false) }
        }}>
          <h3 className="text-sm font-semibold">Change password</h3>
          <div className="grid gap-3 sm:grid-cols-2">
            <Field label="Current password" htmlFor="cp"><Input id="cp" type="password" autoComplete="current-password" value={cur} onChange={(e) => setCur(e.target.value)} required /></Field>
            <Field label="New password" htmlFor="np" hint="At least 8 characters."><Input id="np" type="password" autoComplete="new-password" minLength={8} value={next} onChange={(e) => setNext(e.target.value)} required /></Field>
          </div>
          <ErrorNote error={err} />
          <div><Button type="submit" variant="primary" loading={busy}>Update password</Button></div>
        </form>
        <section className="flex flex-col gap-3">
          <div className="flex items-center gap-3"><h3 className="text-sm font-semibold">Two-factor authentication</h3><Badge tone={me.user.totp_enabled ? 'ok' : 'neutral'}>{me.user.totp_enabled ? 'On' : 'Off'}</Badge></div>
          {!me.user.totp_enabled && !totp && <div><Button onClick={startTotp}>Set up authenticator app</Button></div>}
          {totp && (
            <div className="flex flex-col gap-3 sm:flex-row">
              <img src={totp.qr} alt="TOTP QR code" width={180} height={180} className="rounded-lg border border-line bg-white" />
              <div className="flex flex-1 flex-col gap-3">
                <p className="text-sm text-muted">Scan with an authenticator app, or enter this key manually:</p>
                <code className="break-all rounded-lg bg-surface-2 px-3 py-2 font-mono text-xs">{totp.secret}</code>
                <Field label="Code from the app" htmlFor="tc"><Input id="tc" inputMode="numeric" maxLength={6} value={code} onChange={(e) => setCode(e.target.value)} /></Field>
                <div><Button variant="primary" onClick={async () => {
                  try { await api.post('/auth/totp/enable', { code }); setTotp(null); setCode(''); await queryClient.invalidateQueries({ queryKey: ['me'] }); toast('Two-factor authentication enabled', 'ok') } catch (x) { setErr2(x) }
                }}>Enable</Button></div>
              </div>
            </div>
          )}
          {me.user.totp_enabled && (
            <div className="flex max-w-sm flex-col gap-3">
              <Field label="Confirm your password to turn it off" htmlFor="dp"><Input id="dp" type="password" value={pw2} onChange={(e) => setPw2(e.target.value)} /></Field>
              <div><Button variant="danger" onClick={async () => {
                try { await api.post('/auth/totp/disable', { password: pw2 }); setPw2(''); await queryClient.invalidateQueries({ queryKey: ['me'] }); toast('Two-factor authentication disabled') } catch (x) { setErr2(x) }
              }}>Disable 2FA</Button></div>
            </div>
          )}
          <ErrorNote error={err2} />
        </section>
      </div>
    </Dialog>
  )
}
