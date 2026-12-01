import clsx from 'clsx'
import { ChevronRight } from 'lucide-react'
import { useState } from 'react'
import { Link } from 'react-router-dom'
import { crumbs, filesUrl } from '@/lib/files'

export function Breadcrumbs({ path, onDropTo }: { path: string; onDropTo?: (dest: string, dt: DataTransfer) => void }) {
  const parts = crumbs(path)
  const [over, setOver] = useState<string | null>(null)
  const dnd = (p: string) => onDropTo ? {
    onDragOver: (e: React.DragEvent) => { if (e.dataTransfer.types.includes('application/x-stash')) { e.preventDefault(); setOver(p) } },
    onDragLeave: () => setOver(null),
    onDrop: (e: React.DragEvent) => { setOver(null); if (e.dataTransfer.types.includes('application/x-stash')) { e.preventDefault(); onDropTo(p, e.dataTransfer) } },
  } : {}
  const cls = (p: string) => clsx('rounded px-1.5 py-0.5 transition coarse:py-2.5', over === p ? 'bg-primary-soft text-primary-ink ring-2 ring-primary' : 'hover:bg-surface-2 hover:text-fg')
  return (
    <nav aria-label="Breadcrumb" className="flex min-w-0 flex-wrap items-center gap-1 text-sm text-muted">
      <Link to="/files" className={cls('/')}>Drives</Link>
      {parts.map((c, i) => {
        const last = i === parts.length - 1
        return (
          <span key={c.path} className="flex min-w-0 items-center gap-1">
            <ChevronRight className="h-3.5 w-3.5 shrink-0" aria-hidden />
            {last
              ? <h1 aria-current="page" className="truncate px-1.5 text-xl font-semibold tracking-tight text-fg">{c.name}</h1>
              : <Link to={filesUrl(c.path)} className={clsx(cls(c.path), 'max-w-[10rem] truncate')} {...dnd(c.path)}>{c.name}</Link>}
          </span>
        )
      })}
    </nav>
  )
}
