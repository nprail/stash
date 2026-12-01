export function bytes(n: number, dp = 1): string {
  if (!isFinite(n) || n <= 0) return n === 0 ? '0 B' : '—'
  const u = ['B', 'KB', 'MB', 'GB', 'TB', 'PB']
  const i = Math.min(Math.floor(Math.log(n) / Math.log(1024)), u.length - 1)
  const v = n / 1024 ** i
  return `${v >= 100 || i === 0 ? Math.round(v) : v.toFixed(dp)} ${u[i]}`
}

const MONTHS = ['Jan', 'Feb', 'Mar', 'Apr', 'May', 'Jun', 'Jul', 'Aug', 'Sep', 'Oct', 'Nov', 'Dec']
export function date(unix: number | null | undefined, opts: { short?: boolean } = {}): string {
  if (!unix) return '—'
  const d = new Date(unix * 1000)
  const now = new Date()
  const same = (a: Date, b: Date) => a.toDateString() === b.toDateString()
  if (same(d, now)) return opts.short ? 'Today' : `Today, ${d.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}`
  const y = new Date(now); y.setDate(y.getDate() - 1)
  if (same(d, y)) return 'Yesterday'
  return `${MONTHS[d.getMonth()]} ${d.getDate()}, ${d.getFullYear()}`
}
export function dateTime(unix: number | null | undefined): string {
  if (!unix) return '—'
  const d = new Date(unix * 1000)
  return `${MONTHS[d.getMonth()]} ${d.getDate()}, ${d.getFullYear()} ${d.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}`
}
export function ago(unix: number | null | undefined): string {
  if (!unix) return 'never'
  const s = Math.max(0, Date.now() / 1000 - unix)
  if (s < 60) return 'just now'
  if (s < 3600) return `${Math.floor(s / 60)} min ago`
  if (s < 86400) return `${Math.floor(s / 3600)} h ago`
  if (s < 86400 * 7) return `${Math.floor(s / 86400)} d ago`
  return date(unix, { short: true })
}
export function duration(secs: number | null | undefined): string {
  if (secs == null) return '—'
  if (secs < 60) return `${Math.round(secs)} s`
  if (secs < 3600) return `${Math.round(secs / 60)} min`
  if (secs < 86400) return `${(secs / 3600).toFixed(secs < 36000 ? 1 : 0)} h`
  return `${Math.round(secs / 86400)} d`
}
export const num = (n: number | null | undefined) => (n == null ? '—' : n >= 1e6 ? `${(n / 1e6).toFixed(1)} M` : n.toLocaleString())
export const plural = (n: number, w: string, ws = w + 's') => `${n.toLocaleString()} ${n === 1 ? w : ws}`
