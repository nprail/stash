import { api } from '@/lib/api'

const enc = (b: ArrayBuffer | ArrayBufferView): string => {
  const u = b instanceof ArrayBuffer ? new Uint8Array(b) : new Uint8Array(b.buffer, b.byteOffset, b.byteLength)
  let s = ''
  u.forEach((c) => { s += String.fromCharCode(c) })
  return btoa(s).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '')
}
const dec = (s: string): ArrayBuffer => {
  const b = atob(s.replace(/-/g, '+').replace(/_/g, '/') + '='.repeat((4 - (s.length % 4)) % 4))
  const u = new Uint8Array(b.length)
  for (let i = 0; i < b.length; i++) u[i] = b.charCodeAt(i)
  return u.buffer
}

/** Browsers only offer passkeys on HTTPS pages (and localhost). */
export const passkeysSupported = () => typeof window !== 'undefined' && 'PublicKeyCredential' in window
export const passkeysUsable = () => passkeysSupported() && window.isSecureContext

type Desc = { id: string; type: 'public-key'; transports?: AuthenticatorTransport[] }
type Begin<K extends string> = { challenge_id: string; publicKey: Record<K, unknown> & { challenge: string } & Record<string, unknown> }

const asDesc = (list: unknown): PublicKeyCredentialDescriptor[] => ((list ?? []) as Desc[]).map((d) => ({ ...d, id: dec(d.id) }))

function friendly(e: unknown): Error {
  if (e instanceof DOMException) {
    if (e.name === 'NotAllowedError' || e.name === 'AbortError') return new Error('The passkey prompt was cancelled or timed out.')
    if (e.name === 'InvalidStateError') return new Error('This device already has a passkey for Stash.')
    if (e.name === 'SecurityError') return new Error('Passkeys need this site to be opened over HTTPS with a real host name (not an IP address).')
  }
  return e instanceof Error ? e : new Error('Passkey failed')
}

/** Add a passkey to the signed-in account. Asks the server to re-check the password first. */
export async function addPasskey(password: string, name: string): Promise<void> {
  const o = await api.post<Begin<'rp'>>('/auth/passkeys/register/begin', { password })
  const pk = o.publicKey as unknown as { challenge: string; user: { id: string }; excludeCredentials?: unknown } & Record<string, unknown>
  let cred: PublicKeyCredential | null
  try {
    cred = (await navigator.credentials.create({ publicKey: { ...pk, challenge: dec(pk.challenge), user: { ...pk.user, id: dec(pk.user.id) }, excludeCredentials: asDesc(pk.excludeCredentials) } as unknown as PublicKeyCredentialCreationOptions })) as PublicKeyCredential | null
  } catch (e) { throw friendly(e) }
  if (!cred) throw new Error('No passkey was created.')
  const r = cred.response as AuthenticatorAttestationResponse
  await api.post('/auth/passkeys/register/finish', {
    challenge_id: o.challenge_id, id: cred.id, name: name.trim() || undefined,
    response: { clientDataJSON: enc(r.clientDataJSON), attestationObject: enc(r.attestationObject), transports: r.getTransports?.() ?? [] },
  })
}

/** Sign in with a passkey. With a `ticket` (password already accepted) it is the second factor; without, it is the only factor. */
export async function signInWithPasskey(ticket?: string): Promise<void> {
  const o = await api.post<Begin<'rpId'>>('/auth/passkeys/login/begin', { ticket })
  const pk = o.publicKey as unknown as { challenge: string; allowCredentials?: unknown } & Record<string, unknown>
  let cred: PublicKeyCredential | null
  try {
    cred = (await navigator.credentials.get({ publicKey: { ...pk, challenge: dec(pk.challenge), allowCredentials: asDesc(pk.allowCredentials) } as unknown as PublicKeyCredentialRequestOptions })) as PublicKeyCredential | null
  } catch (e) { throw friendly(e) }
  if (!cred) throw new Error('No passkey was chosen.')
  const r = cred.response as AuthenticatorAssertionResponse
  await api.post('/auth/passkeys/login/finish', {
    challenge_id: o.challenge_id, id: cred.id, ticket,
    response: { clientDataJSON: enc(r.clientDataJSON), authenticatorData: enc(r.authenticatorData), signature: enc(r.signature), userHandle: r.userHandle ? enc(r.userHandle) : undefined },
  })
}
