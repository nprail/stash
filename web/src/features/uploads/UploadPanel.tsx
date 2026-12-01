import clsx from 'clsx'
import { AlertCircle, CheckCircle2, ChevronDown, ChevronUp, RotateCw, X } from 'lucide-react'
import { bytes, duration } from '@/lib/format'
import { Progress } from '@/components/ui'
import { useUploads } from '@/lib/uploads'

export function UploadPanel() {
  const { items, open, setOpen, cancel, clearDone, retry } = useUploads()
  if (items.length === 0) return null
  const active = items.filter((u) => u.status === 'uploading' || u.status === 'queued')
  const total = items.reduce((s, u) => s + (u.status === 'cancelled' ? 0 : u.size), 0)
  const done = items.reduce((s, u) => s + (u.status === 'cancelled' ? 0 : u.uploaded), 0)
  const frac = total ? done / total : 1
  const current = items.find((u) => u.status === 'uploading')
  const elapsed = current?.startedAt ? (Date.now() - current.startedAt) / 1000 : 0
  const speed = current && elapsed > 0.5 ? current.uploaded / elapsed : 0
  const left = speed > 0 && current ? (current.size - current.uploaded) / speed : null
  const errors = items.filter((u) => u.status === 'error').length
  const title = active.length ? `Uploading ${active.length} file${active.length === 1 ? '' : 's'}` : errors ? `${errors} upload${errors === 1 ? '' : 's'} failed` : `Uploaded ${items.filter((u) => u.status === 'done').length} file${items.length === 1 ? '' : 's'}`
  return (
    <div className="fixed bottom-4 right-4 z-40 w-[min(92vw,340px)] rounded-xl bg-[#1C1917] text-white shadow-pop dark:border dark:border-line" role="region" aria-label="Uploads">
      <div className="flex items-center gap-2 px-4 py-3">
        <div className="min-w-0 flex-1">
          <div className="flex justify-between text-[13px] font-semibold"><span>{title}</span>{active.length > 0 && <span>{Math.round(frac * 100)}%</span>}</div>
        </div>
        <button aria-label={open ? 'Collapse uploads' : 'Expand uploads'} onClick={() => setOpen(!open)} className="rounded p-1 hover:bg-white/10">{open ? <ChevronDown className="h-4 w-4" /> : <ChevronUp className="h-4 w-4" />}</button>
        {active.length === 0 && <button aria-label="Dismiss" onClick={clearDone} className="rounded p-1 hover:bg-white/10"><X className="h-4 w-4" /></button>}
      </div>
      {active.length > 0 && <div className="px-4 pb-3"><Progress value={frac} tone="light" className="bg-[#44403C]" />
        <div className="mt-2 truncate text-xs text-[#D6D3D1]">{current ? `${current.name} · ${speed ? `${bytes(speed)}/s` : '…'}${left != null ? ` · ${duration(left)} left` : ''}` : 'Waiting…'}</div></div>}
      {open && (
        <ul className="max-h-60 divide-y divide-white/10 overflow-y-auto border-t border-white/10">
          {items.map((u) => (
            <li key={u.id} className="flex items-center gap-2.5 px-4 py-2 text-xs">
              {u.status === 'done' ? <CheckCircle2 className="h-4 w-4 shrink-0 text-emerald-400" /> : u.status === 'error' ? <AlertCircle className="h-4 w-4 shrink-0 text-red-400" /> : <span className="h-4 w-4 shrink-0 text-center text-[10px] text-[#A8A29E]">{u.status === 'uploading' ? `${Math.round((u.uploaded / Math.max(1, u.size)) * 100)}` : '…'}</span>}
              <div className="min-w-0 flex-1"><div className={clsx('truncate', u.status === 'cancelled' && 'line-through opacity-60')}>{u.name}</div>
                <div className="truncate text-[#A8A29E]">{u.status === 'error' ? u.error : bytes(u.size)}</div></div>
              {u.status === 'error' && <button aria-label={`Retry ${u.name}`} onClick={() => retry(u.id)} className="rounded p-1 hover:bg-white/10"><RotateCw className="h-3.5 w-3.5" /></button>}
              {(u.status === 'queued' || u.status === 'uploading') && <button aria-label={`Cancel ${u.name}`} onClick={() => cancel(u.id)} className="rounded p-1 hover:bg-white/10"><X className="h-3.5 w-3.5" /></button>}
            </li>
          ))}
        </ul>
      )}
    </div>
  )
}
