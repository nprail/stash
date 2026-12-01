import clsx from 'clsx'
import { Loader2 } from 'lucide-react'
import * as Switch from '@radix-ui/react-switch'
import { forwardRef, type ButtonHTMLAttributes, type InputHTMLAttributes, type ReactNode, type SelectHTMLAttributes } from 'react'

type Variant = 'primary' | 'secondary' | 'ghost' | 'danger' | 'soft'
const V: Record<Variant, string> = {
  primary: 'bg-primary text-primary-fg hover:brightness-110 border-transparent',
  secondary: 'bg-surface text-fg border-line-strong hover:bg-surface-2',
  ghost: 'bg-transparent text-fg-2 border-transparent hover:bg-surface-2',
  danger: 'bg-surface text-danger border-line-strong hover:bg-danger-soft',
  soft: 'bg-surface text-primary-ink border-primary-line hover:bg-primary-soft',
}
export const Button = forwardRef<HTMLButtonElement, ButtonHTMLAttributes<HTMLButtonElement> & { variant?: Variant; size?: 'sm' | 'md' | 'lg'; loading?: boolean; icon?: ReactNode }>(
  ({ variant = 'secondary', size = 'md', loading, icon, className, children, disabled, ...p }, ref) => (
    <button
      ref={ref}
      disabled={disabled || loading}
      className={clsx('inline-flex shrink-0 select-none items-center justify-center gap-2 rounded-lg border font-semibold transition disabled:cursor-not-allowed disabled:opacity-50',
        size === 'sm' ? 'h-8 px-3 text-[13px] coarse:h-10' : size === 'lg' ? 'h-11 rounded-xl px-[18px] text-sm' : 'h-9 px-3.5 text-[13px] coarse:h-10', V[variant], className)}
      {...p}
    >
      {loading ? <Loader2 className="h-4 w-4 animate-spin" aria-hidden /> : icon}
      {children}
    </button>
  ),
)
Button.displayName = 'Button'

export function IconButton({ label, className, children, ...p }: ButtonHTMLAttributes<HTMLButtonElement> & { label: string }) {
  return (
    <button aria-label={label} title={label} className={clsx('inline-flex h-9 w-9 items-center justify-center rounded-lg text-fg-2 transition hover:bg-surface-2 disabled:opacity-40 coarse:h-11 coarse:w-11', className)} {...p}>
      {children}
    </button>
  )
}

export const Input = forwardRef<HTMLInputElement, InputHTMLAttributes<HTMLInputElement>>(({ className, ...p }, ref) => (
  <input ref={ref} className={clsx('h-10 rounded-lg border border-line-strong bg-surface px-3 text-sm text-fg placeholder:text-muted/70 disabled:opacity-60', /(^|\s)w-/.test(className ?? '') ? '' : 'w-full', className)} {...p} />
))
Input.displayName = 'Input'

export function Select({ className, children, ...p }: SelectHTMLAttributes<HTMLSelectElement>) {
  return <select className={clsx('h-10 rounded-lg border border-line-strong bg-surface px-2.5 text-sm text-fg', /(^|\s)w-/.test(className ?? '') ? '' : 'w-full', className)} {...p}>{children}</select>
}

export function Field({ label, hint, children, htmlFor, className }: { label: string; hint?: ReactNode; children: ReactNode; htmlFor?: string; className?: string }) {
  return (
    <div className={clsx('flex flex-col gap-1.5', className)}>
      <label htmlFor={htmlFor} className="text-xs font-semibold text-muted">{label}</label>
      {children}
      {hint && <div className="text-xs text-muted">{hint}</div>}
    </div>
  )
}

export function Toggle({ checked, onChange, label, disabled }: { checked: boolean; onChange: (b: boolean) => void; label: string; disabled?: boolean }) {
  return (
    <Switch.Root checked={checked} onCheckedChange={onChange} aria-label={label} disabled={disabled}
      className="relative h-6 w-11 shrink-0 rounded-full bg-line-strong transition data-[state=checked]:bg-primary disabled:opacity-50">
      <Switch.Thumb className="block h-5 w-5 translate-x-0.5 rounded-full bg-white shadow transition data-[state=checked]:translate-x-[22px]" />
    </Switch.Root>
  )
}

export function Badge({ tone = 'neutral', children, className }: { tone?: 'neutral' | 'ok' | 'bad' | 'warn' | 'primary' | 'teal'; children: ReactNode; className?: string }) {
  const t = { neutral: 'bg-surface-2 text-fg-2', ok: 'bg-ok-soft text-ok', bad: 'bg-danger-soft text-danger', warn: 'bg-warn-soft text-warn', primary: 'bg-primary-soft text-primary-ink', teal: 'bg-ok-soft text-teal' }[tone]
  return <span className={clsx('inline-flex items-center gap-1 rounded-full px-2.5 py-0.5 text-xs font-semibold', t, className)}>{children}</span>
}

export function Progress({ value, tone = 'primary', className }: { value: number; tone?: 'primary' | 'teal' | 'light'; className?: string }) {
  const bar = tone === 'teal' ? 'bg-teal' : tone === 'light' ? 'bg-primary-line' : 'bg-primary'
  return (
    <div role="progressbar" aria-valuenow={Math.round(value * 100)} aria-valuemin={0} aria-valuemax={100} className={clsx('h-1.5 overflow-hidden rounded-full bg-line', className)}>
      <div className={clsx('h-full rounded-full transition-[width] duration-300', bar)} style={{ width: `${Math.max(0, Math.min(1, value)) * 100}%` }} />
    </div>
  )
}

export function Spinner({ className }: { className?: string }) { return <Loader2 className={clsx('h-5 w-5 animate-spin text-muted', className)} aria-label="Loading" /> }

export function Empty({ icon, title, children }: { icon?: ReactNode; title: string; children?: ReactNode }) {
  return (
    <div className="flex flex-col items-center justify-center gap-2 px-6 py-16 text-center">
      {icon && <div className="mb-1 flex h-12 w-12 items-center justify-center rounded-full bg-surface-2 text-muted">{icon}</div>}
      <div className="text-base font-semibold">{title}</div>
      {children && <div className="max-w-sm text-sm text-muted">{children}</div>}
    </div>
  )
}

export function Card({ className, children }: { className?: string; children: ReactNode }) {
  return <section className={clsx('rounded-xl border border-line bg-surface', className)}>{children}</section>
}

export function ErrorNote({ error }: { error: unknown }) {
  if (!error) return null
  return <div role="alert" className="rounded-lg bg-danger-soft px-3 py-2 text-sm text-danger">{(error as Error).message ?? String(error)}</div>
}

export function CopyButton({ text, label = 'Copy', className }: { text: string; label?: string; className?: string }) {
  return (
    <Button variant="soft" size="sm" className={className} onClick={async (e) => {
      const b = e.currentTarget
      try { await navigator.clipboard.writeText(text) } catch {
        const t = document.createElement('textarea'); t.value = text; document.body.appendChild(t); t.select(); document.execCommand('copy'); t.remove()
      }
      const old = b.textContent; b.textContent = 'Copied'; setTimeout(() => { b.textContent = old }, 1400)
    }}>{label}</Button>
  )
}
