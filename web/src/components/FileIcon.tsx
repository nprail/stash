import clsx from 'clsx'
import { Folder, HardDrive } from 'lucide-react'
import { useState } from 'react'
import { urls } from '@/lib/api'
import { badge, hasThumb, kindOf } from '@/lib/files'
import type { Entry } from '@/lib/types'

export function FolderGlyph({ size = 28, drive = false }: { size?: number; drive?: boolean }) {
  return drive
    ? <HardDrive width={size} height={size} className="text-primary" strokeWidth={1.6} aria-hidden />
    : <Folder width={size} height={size} className="fill-primary-line text-primary" strokeWidth={1.6} strokeLinejoin="round" aria-hidden />
}

const TONES: Record<string, string> = {
  pdf: 'text-danger', xls: 'text-ok', xlsx: 'text-ok', csv: 'text-ok', doc: 'text-primary-ink', docx: 'text-primary-ink', md: 'text-teal', zip: 'text-warn',
}

export function ExtBadge({ e, className }: { e: Pick<Entry, 'ext' | 'is_dir'>; className?: string }) {
  return (
    <span className={clsx('flex h-6 w-[34px] shrink-0 items-center justify-center rounded-md border border-line bg-surface-2 text-[10px] font-bold', TONES[(e.ext ?? '').toLowerCase()] ?? 'text-fg-2', className)} aria-hidden>
      {badge(e)}
    </span>
  )
}

export function Thumb({ e, className, w = 256 }: { e: Entry; className?: string; w?: number }) {
  const [failed, setFailed] = useState(false)
  if (e.is_dir) return <div className={clsx('flex items-center justify-center', className)}><FolderGlyph size={48} /></div>
  if (hasThumb(e) && !failed) {
    return <img src={urls.thumb(e.path, w)} alt="" loading="lazy" decoding="async" onError={() => setFailed(true)} className={clsx('object-cover', className)} />
  }
  const k = kindOf(e)
  return (
    <div className={clsx('flex flex-col items-center justify-center gap-1 bg-surface-2', className)}>
      <span className={clsx('text-2xl font-bold tracking-tight', TONES[(e.ext ?? '').toLowerCase()] ?? 'text-fg-2')}>{badge(e)}</span>
      <span className="text-[11px] capitalize text-muted">{k === 'other' ? 'file' : k}</span>
    </div>
  )
}
