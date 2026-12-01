export class ApiError extends Error {
  status: number
  code: string
  data: Record<string, unknown>
  constructor(status: number, code: string, message: string, data: Record<string, unknown> = {}) {
    super(message)
    this.status = status
    this.code = code
    this.data = data
  }
}

let csrf: string | null = null
export const setCsrf = (t: string | null) => { csrf = t }
export const getCsrf = () => csrf

type Opts = { body?: unknown; query?: Record<string, string | number | boolean | undefined | null>; raw?: BodyInit; headers?: Record<string, string>; signal?: AbortSignal }

export function qs(query?: Opts['query']): string {
  if (!query) return ''
  const p = new URLSearchParams()
  for (const [k, v] of Object.entries(query)) if (v !== undefined && v !== null && v !== '') p.set(k, String(v))
  const s = p.toString()
  return s ? `?${s}` : ''
}

async function request<T>(method: string, path: string, o: Opts = {}): Promise<T> {
  const headers: Record<string, string> = { ...o.headers }
  let body: BodyInit | undefined = o.raw
  if (o.body !== undefined) { body = JSON.stringify(o.body); headers['Content-Type'] = 'application/json' }
  if (method !== 'GET' && csrf) headers['X-CSRF-Token'] = csrf
  const res = await fetch(`/api/v1${path}${qs(o.query)}`, { method, headers, body, credentials: 'same-origin', signal: o.signal })
  if (!res.ok) {
    let j: Record<string, unknown> = {}
    try { j = await res.json() } catch { /* not json */ }
    if (res.status === 401 && j.error !== 'totp_required' && j.error !== 'second_factor_required' && !path.startsWith('/auth/login') && !path.startsWith('/auth/passkeys/login') && !path.startsWith('/public/')) window.dispatchEvent(new Event('stash:unauthorized'))
    throw new ApiError(res.status, String(j.error ?? 'error'), String(j.message ?? res.statusText), j)
  }
  if (res.status === 204) return undefined as T
  const ct = res.headers.get('content-type') ?? ''
  return (ct.includes('json') ? await res.json() : await res.text()) as T
}

export const api = {
  get: <T,>(p: string, query?: Opts['query'], signal?: AbortSignal) => request<T>('GET', p, { query, signal }),
  post: <T,>(p: string, body?: unknown, query?: Opts['query']) => request<T>('POST', p, { body, query }),
  put: <T,>(p: string, body?: unknown, query?: Opts['query']) => request<T>('PUT', p, { body, query }),
  patch: <T,>(p: string, body?: unknown) => request<T>('PATCH', p, { body }),
  del: <T,>(p: string, body?: unknown) => request<T>('DELETE', p, { body }),
}

export const urls = {
  content: (path: string, download = false) => `/api/v1/files/content${qs({ path, download: download ? 1 : undefined })}`,
  thumb: (path: string, w = 256) => `/api/v1/files/thumb${qs({ path, w })}`,
  zip: (paths: string[]) => `/api/v1/files/zip?${paths.map((p) => `path=${encodeURIComponent(p)}`).join('&')}`,
  share: (token: string) => `${location.origin}/s/${token}`,
  pub: (token: string, what: string, q?: Opts['query']) => `/api/v1/public/shares/${token}/${what}${qs(q)}`,
}

export async function fetchText(path: string, maxBytes = 1_000_000): Promise<{ text: string; truncated: boolean }> {
  const res = await fetch(urls.content(path), { headers: { Range: `bytes=0-${maxBytes - 1}` }, credentials: 'same-origin' })
  if (!res.ok && res.status !== 206) throw new ApiError(res.status, 'error', res.statusText)
  const total = Number((res.headers.get('content-range') ?? '').split('/')[1] ?? 0)
  return { text: await res.text(), truncated: res.status === 206 && total > maxBytes }
}
