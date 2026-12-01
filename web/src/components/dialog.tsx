import * as D from '@radix-ui/react-dialog'
import clsx from 'clsx'
import { X } from 'lucide-react'
import { useState, type FormEvent, type ReactNode } from 'react'
import { Button, ErrorNote, Input } from './ui'

export function Dialog({ open, onOpenChange, title, description, children, footer, wide, className }: {
  open: boolean; onOpenChange: (b: boolean) => void; title: ReactNode; description?: ReactNode; children?: ReactNode; footer?: ReactNode; wide?: boolean | 'xl'; className?: string
}) {
  return (
    <D.Root open={open} onOpenChange={onOpenChange}>
      <D.Portal>
        <D.Overlay className="fixed inset-0 z-50 bg-black/40 backdrop-blur-[1px]" />
        <D.Content
          className={clsx('fixed left-1/2 top-1/2 z-50 flex max-h-[88vh] w-[calc(100vw-24px)] -translate-x-1/2 -translate-y-1/2 animate-in flex-col rounded-2xl border border-line bg-surface shadow-pop',
            wide === 'xl' ? 'max-w-4xl' : wide ? 'max-w-2xl' : 'max-w-md', className)}
        >
          <div className="flex items-start justify-between gap-4 px-6 pb-3 pt-5">
            <div className="min-w-0">
              <D.Title className="truncate text-lg font-bold tracking-tight">{title}</D.Title>
              {description ? <D.Description className="mt-0.5 text-[13px] text-muted">{description}</D.Description> : <D.Description className="sr-only">{typeof title === 'string' ? title : 'Dialog'}</D.Description>}
            </div>
            <D.Close aria-label="Close" className="-mr-2 -mt-1 rounded-lg p-2 text-muted hover:bg-surface-2 coarse:p-3"><X className="h-[18px] w-[18px]" /></D.Close>
          </div>
          <div className="min-h-0 flex-1 overflow-y-auto px-6 pb-4">{children}</div>
          {footer && <div className="flex items-center justify-end gap-2 border-t border-line px-6 py-3.5">{footer}</div>}
        </D.Content>
      </D.Portal>
    </D.Root>
  )
}

export function ConfirmDialog({ open, onOpenChange, title, body, confirm = 'Confirm', danger, onConfirm }: {
  open: boolean; onOpenChange: (b: boolean) => void; title: string; body: ReactNode; confirm?: string; danger?: boolean; onConfirm: () => Promise<unknown> | void
}) {
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState<unknown>(null)
  return (
    <Dialog open={open} onOpenChange={(b) => { if (!b) setErr(null); onOpenChange(b) }} title={title}
      footer={<>
        <Button variant="secondary" onClick={() => onOpenChange(false)}>Cancel</Button>
        <Button variant={danger ? 'danger' : 'primary'} loading={busy} onClick={async () => {
          setBusy(true); setErr(null)
          try { await onConfirm(); onOpenChange(false) } catch (e) { setErr(e) } finally { setBusy(false) }
        }}>{confirm}</Button>
      </>}>
      <div className="text-sm text-fg-2">{body}</div>
      <div className="mt-3"><ErrorNote error={err} /></div>
    </Dialog>
  )
}

export function PromptDialog({ open, onOpenChange, title, label, initial = '', submit = 'Save', onSubmit, select }: {
  open: boolean; onOpenChange: (b: boolean) => void; title: string; label: string; initial?: string; submit?: string; onSubmit: (v: string) => Promise<unknown>; select?: boolean
}) {
  const [v, setV] = useState(initial)
  const [busy, setBusy] = useState(false)
  const [err, setErr] = useState<unknown>(null)
  const go = async (e: FormEvent) => {
    e.preventDefault()
    if (!v.trim()) return
    setBusy(true); setErr(null)
    try { await onSubmit(v.trim()); onOpenChange(false) } catch (x) { setErr(x) } finally { setBusy(false) }
  }
  return (
    <Dialog open={open} onOpenChange={onOpenChange} title={title}>
      <form onSubmit={go} className="flex flex-col gap-3 pt-1">
        <label htmlFor="prompt-input" className="text-xs font-semibold text-muted">{label}</label>
        <Input id="prompt-input" autoFocus value={v} onChange={(e) => setV(e.target.value)} onFocus={(e) => {
          if (select) { const dot = e.target.value.lastIndexOf('.'); e.target.setSelectionRange(0, dot > 0 ? dot : e.target.value.length) }
        }} />
        <ErrorNote error={err} />
        <div className="flex justify-end gap-2 pt-1">
          <Button type="button" variant="secondary" onClick={() => onOpenChange(false)}>Cancel</Button>
          <Button type="submit" variant="primary" loading={busy}>{submit}</Button>
        </div>
      </form>
    </Dialog>
  )
}
