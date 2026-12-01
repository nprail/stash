import clsx from 'clsx'
import { CheckCircle2, Info, X, XCircle } from 'lucide-react'
import { useToasts } from '@/lib/store'

export function Toaster() {
  const { items, dismiss } = useToasts()
  return (
    <div className="pointer-events-none fixed bottom-4 left-1/2 z-[70] flex w-[min(92vw,420px)] -translate-x-1/2 flex-col gap-2" role="status" aria-live="polite">
      {items.map((t) => (
        <div key={t.id} className={clsx('pointer-events-auto flex animate-in items-start gap-2.5 rounded-xl px-4 py-3 text-sm shadow-pop', t.kind === 'error' ? 'bg-danger-soft text-danger' : 'bg-[#1C1917] text-white dark:bg-fg dark:text-bg')}>
          {t.kind === 'error' ? <XCircle className="mt-0.5 h-4 w-4 shrink-0" /> : t.kind === 'ok' ? <CheckCircle2 className="mt-0.5 h-4 w-4 shrink-0" /> : <Info className="mt-0.5 h-4 w-4 shrink-0" />}
          <div className="min-w-0 flex-1 break-words">{t.msg}</div>
          <button aria-label="Dismiss" onClick={() => dismiss(t.id)} className="opacity-70 hover:opacity-100"><X className="h-4 w-4" /></button>
        </div>
      ))}
    </div>
  )
}
