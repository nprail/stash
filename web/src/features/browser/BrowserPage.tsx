import * as Ctx from '@radix-ui/react-context-menu'
import * as Dropdown from '@radix-ui/react-dropdown-menu'
import { useVirtualizer } from '@tanstack/react-virtual'
import clsx from 'clsx'
import { ArrowDown, ArrowUp, Copy, Download, Eye, FolderInput, FilePen, FilePlus2, FolderPlus, LayoutGrid, Link2, List, Lock, MoreVertical, Pencil, Trash2, UploadCloud, X, FolderOpen } from 'lucide-react'
import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useNavigate, useParams, useSearchParams } from 'react-router-dom'
import { PromptDialog } from '@/components/dialog'
import { ExtBadge, FolderGlyph, Thumb } from '@/components/FileIcon'
import { Badge, Button, Empty, ErrorNote, Select, Spinner } from '@/components/ui'
import { docFormat, editUrl } from '@/lib/docs'
import { filesUrl, joinPath, previewable } from '@/lib/files'
import { api } from '@/lib/api'
import { bytes, date } from '@/lib/format'
import { useFolder, useMedia } from '@/lib/hooks'
import { useShell, useUi } from '@/lib/store'
import type { Entry } from '@/lib/types'
import { filesFromDrop, useUploads } from '@/lib/uploads'
import { PreviewDialog } from '@/features/preview/PreviewDialog'
import { ShareDialog } from '@/features/shares/ShareDialog'
import { Breadcrumbs } from './Breadcrumbs'
import { FolderPicker } from './FolderPicker'
import { download, useFileOps } from './ops'

type Act = {
  open: (e: Entry) => void; preview: (e: Entry) => void; download: (es: Entry[]) => void; share: (e: Entry) => void
  edit: (e: Entry) => void; rename: (e: Entry) => void; move: (es: Entry[]) => void; copy: (es: Entry[]) => void; del: (es: Entry[]) => void
}

const FILTERS = [['all', 'All items'], ['folder', 'Folders'], ['image', 'Images'], ['document', 'Documents'], ['pdf', 'PDFs'], ['spreadsheet', 'Spreadsheets'], ['video', 'Video'], ['audio', 'Audio'], ['archive', 'Archives']]

function ActionItems({ Item, Sep, es, writable, act }: { Item: typeof Ctx.Item; Sep: typeof Ctx.Separator; es: Entry[]; writable: boolean; act: Act }) {
  const one = es.length === 1 ? es[0] : null
  const cls = 'flex cursor-pointer select-none items-center gap-2.5 rounded-lg px-3 py-2 coarse:py-3 text-sm outline-none data-[highlighted]:bg-surface-2 data-[disabled]:opacity-40'
  const row = (label: string, Icon: typeof Eye, fn: () => void, o: { danger?: boolean; disabled?: boolean } = {}) => (
    <Item className={clsx(cls, o.danger && 'text-danger')} disabled={o.disabled} onSelect={() => { setTimeout(fn, 40) }}><Icon className="h-4 w-4" aria-hidden />{label}</Item>
  )
  return (<>
    {one && row(one.is_dir ? 'Open' : 'Open preview', one.is_dir ? FolderOpen : Eye, () => act.open(one), { disabled: !one.is_dir && !previewable(one) })}
    {one && docFormat(one) && row('Edit', FilePen, () => act.edit(one), { disabled: !writable })}
    {row('Download', Download, () => act.download(es))}
    {one && row('Share…', Link2, () => act.share(one))}
    <Sep className="my-1 h-px bg-line" />
    {one && row('Rename', Pencil, () => act.rename(one), { disabled: !writable })}
    {row('Move to…', FolderInput, () => act.move(es), { disabled: !writable })}
    {row(one ? 'Make a copy…' : 'Copy to…', Copy, () => act.copy(es))}
    <Sep className="my-1 h-px bg-line" />
    {row('Move to trash', Trash2, () => act.del(es), { danger: true, disabled: !writable })}
  </>)
}

export function BrowserPage() {
  const splat = useParams()['*'] ?? ''
  const path = '/' + splat.replace(/\/+$/, '')
  const nav = useNavigate()
  const [sp, setSp] = useSearchParams()
  const previewPath = sp.get('preview')
  const q = sp.get('q') ?? ''
  const kind = sp.get('type') ?? 'all'
  const { view, sort, order, setView, setSort } = useUi()
  const coarse = useMedia('(pointer: coarse)')
  const data = useFolder(path, sort, order, q, kind)
  const ops = useFileOps()
  const enqueue = useUploads((s) => s.enqueue)
  const setHelp = useShell((s) => s.setHelp)

  const items = useMemo(() => data.data?.pages.flatMap((p) => p.items) ?? [], [data.data])
  const meta = data.data?.pages[0]
  const writable = meta?.access === 'write' && !meta?.read_only
  const isRoot = path === '/'

  const [sel, setSel] = useState<Set<string>>(new Set())
  const [anchor, setAnchor] = useState<number | null>(null)
  const [cursor, setCursor] = useState(0)
  const [dropTarget, setDropTarget] = useState<string | null>(null)
  const [fileDrag, setFileDrag] = useState(false)
  const [dlg, setDlg] = useState<{ type: 'mkdir' } | { type: 'newdoc'; ext: 'docx' | 'md' | 'txt' } | { type: 'rename'; e: Entry } | { type: 'move' | 'copy'; es: Entry[] } | { type: 'share'; e: Entry } | null>(null)
  useEffect(() => { setSel(new Set()); setAnchor(null); setCursor(0) }, [path, q, kind])

  const byPath = useMemo(() => new Map(items.map((i) => [i.path, i])), [items])
  const selected = useMemo(() => items.filter((i) => sel.has(i.path)), [items, sel])
  const targets = (e: Entry) => (sel.has(e.path) ? selected : [e])

  const setParam = (k: string, v: string | null) => setSp((p) => { const n = new URLSearchParams(p); if (v) n.set(k, v); else n.delete(k); return n }, { replace: k === 'preview' && !!v })
  const openEntry = useCallback((e: Entry) => { if (e.is_dir) nav(filesUrl(e.path)); else if (previewable(e)) setParam('preview', e.path); else download([e]) }, [nav]) // eslint-disable-line react-hooks/exhaustive-deps

  const act: Act = {
    open: openEntry, preview: openEntry, download: (es) => download(es),
    share: (e) => setDlg({ type: 'share', e }), edit: (e) => nav(editUrl(e.path)), rename: (e) => setDlg({ type: 'rename', e }),
    move: (es) => setDlg({ type: 'move', es }), copy: (es) => setDlg({ type: 'copy', es }),
    del: (es) => { void ops.trash(es.map((e) => e.path)).catch((e) => alert(e.message)); setSel(new Set()) },
  }

  // ── drag & drop ──
  const dropPaths = async (dest: string, dt: DataTransfer) => {
    if (dt.types.includes('application/x-stash')) {
      const paths: string[] = JSON.parse(dt.getData('application/x-stash'))
      const ok = paths.filter((p) => p !== dest && !dest.startsWith(p + '/') && p.slice(0, p.lastIndexOf('/')) !== dest)
      if (ok.length) { try { await ops.move(ok, dest) } catch (e) { alert((e as Error).message) } setSel(new Set()) }
    } else if (dt.types.includes('Files')) {
      const files = await filesFromDrop(dt)
      if (files.length) enqueue(files.map((f) => ({ file: f.file, dest: joinPath(dest, f.rel) })))
    }
  }
  const rowDnd = (e: Entry) => ({
    draggable: writable,
    onDragStart: (ev: React.DragEvent) => {
      const paths = sel.has(e.path) ? [...sel] : [e.path]
      if (!sel.has(e.path)) setSel(new Set([e.path]))
      ev.dataTransfer.setData('application/x-stash', JSON.stringify(paths)); ev.dataTransfer.effectAllowed = 'move'
    },
    ...(e.is_dir ? {
      onDragOver: (ev: React.DragEvent) => { if (ev.dataTransfer.types.includes('application/x-stash') || ev.dataTransfer.types.includes('Files')) { ev.preventDefault(); ev.stopPropagation(); setDropTarget(e.path) } },
      onDragLeave: () => setDropTarget((d) => (d === e.path ? null : d)),
      onDrop: (ev: React.DragEvent) => { ev.preventDefault(); ev.stopPropagation(); setDropTarget(null); setFileDrag(false); void dropPaths(e.path, ev.dataTransfer) },
    } : {}),
  })

  // ── selection ──
  const clickRow = (ev: React.MouseEvent, e: Entry, i: number) => {
    setCursor(i)
    if (coarse && !ev.shiftKey && !ev.metaKey && !ev.ctrlKey) { openEntry(e); return }
    if (ev.shiftKey && anchor !== null) {
      const [a, b] = [Math.min(anchor, i), Math.max(anchor, i)]
      setSel(new Set(items.slice(a, b + 1).map((x) => x.path)))
    } else if (ev.metaKey || ev.ctrlKey) {
      setSel((s) => { const n = new Set(s); if (n.has(e.path)) n.delete(e.path); else n.add(e.path); return n }); setAnchor(i)
    } else { setSel(new Set([e.path])); setAnchor(i) }
  }
  const toggleRow = (e: Entry, i: number) => { setSel((s) => { const n = new Set(s); if (n.has(e.path)) n.delete(e.path); else n.add(e.path); return n }); setAnchor(i); setCursor(i) }

  // ── virtualization ──
  const scrollRef = useRef<HTMLDivElement>(null)
  const [width, setWidth] = useState(900)
  useEffect(() => {
    const el = scrollRef.current
    if (!el) return
    const ro = new ResizeObserver(() => setWidth(el.clientWidth))
    ro.observe(el)
    setWidth(el.clientWidth)
    return () => ro.disconnect()
  }, [isRoot])
  const cols = view === 'grid' ? Math.max(2, Math.floor((width - 32) / 188)) : 1
  const rowCount = Math.ceil(items.length / cols)
  const virt = useVirtualizer({ count: rowCount, getScrollElement: () => scrollRef.current, estimateSize: () => (view === 'grid' ? 208 : width < 640 ? 56 : 52), overscan: 8, getItemKey: (i) => `${view}-${i}` })
  useEffect(() => { virt.measure() }, [view, cols]) // eslint-disable-line react-hooks/exhaustive-deps
  const vItems = virt.getVirtualItems()
  const lastRow = vItems[vItems.length - 1]?.index ?? 0
  useEffect(() => { if (lastRow >= rowCount - 6 && data.hasNextPage && !data.isFetchingNextPage) void data.fetchNextPage() }, [lastRow, rowCount, data.hasNextPage, data.isFetchingNextPage]) // eslint-disable-line react-hooks/exhaustive-deps

  // ── keyboard ──
  useEffect(() => {
    const h = (ev: KeyboardEvent) => {
      const t = ev.target as HTMLElement | null
      if (t && (/^(INPUT|TEXTAREA|SELECT)$/.test(t.tagName) || t.isContentEditable)) return
      if (document.querySelector('[role="dialog"], [role="menu"]')) return
      const meta = ev.metaKey || ev.ctrlKey
      const move = (d: number, extend: boolean) => {
        ev.preventDefault()
        const n = Math.max(0, Math.min(items.length - 1, cursor + d))
        setCursor(n); virt.scrollToIndex(Math.floor(n / cols))
        const e = items[n]; if (!e) return
        if (extend && anchor !== null) { const [a, b] = [Math.min(anchor, n), Math.max(anchor, n)]; setSel(new Set(items.slice(a, b + 1).map((x) => x.path))) }
        else { setSel(new Set([e.path])); setAnchor(n) }
      }
      if (ev.key === 'ArrowDown') move(cols, ev.shiftKey)
      else if (ev.key === 'ArrowUp') move(-cols, ev.shiftKey)
      else if (ev.key === 'ArrowRight' && cols > 1) move(1, ev.shiftKey)
      else if (ev.key === 'ArrowLeft' && cols > 1) move(-1, ev.shiftKey)
      else if (ev.key === ' ' && items[cursor]) { ev.preventDefault(); toggleRow(items[cursor], cursor) }
      else if (ev.key === 'Enter' && !meta) { const e = selected.length === 1 ? selected[0] : items[cursor]; if (e) { ev.preventDefault(); openEntry(e) } }
      else if (ev.key.toLowerCase() === 'p' && !meta && selected.length === 1 && !selected[0].is_dir) setParam('preview', selected[0].path)
      else if (meta && ev.key.toLowerCase() === 'a') { ev.preventDefault(); setSel(new Set(items.map((i) => i.path))) }
      else if (ev.key === 'Escape') { setSel(new Set()) }
      else if ((ev.key === 'Delete' || ev.key === 'Backspace') && selected.length && writable) { ev.preventDefault(); act.del(selected) }
      else if (ev.key === 'F2' && selected.length === 1 && writable) { ev.preventDefault(); setDlg({ type: 'rename', e: selected[0] }) }
      else if (ev.key === 'N' && ev.shiftKey && writable) { ev.preventDefault(); setDlg({ type: 'mkdir' }) }
      else if (ev.key === '?') setHelp(true)
    }
    addEventListener('keydown', h)
    return () => removeEventListener('keydown', h)
  })

  const driveCards = isRoot ? (meta?.items ?? []) : []
  const sortIcon = (k: string) => (sort === k ? (order === 'asc' ? <ArrowUp className="h-3 w-3" /> : <ArrowDown className="h-3 w-3" />) : null)

  // ── render helpers ──
  const listRow = (e: Entry, i: number) => {
    const isSel = sel.has(e.path)
    return (
      <Ctx.Root key={e.path} onOpenChange={(o) => { if (o && !sel.has(e.path)) { setSel(new Set([e.path])); setAnchor(i) } }}>
        <Ctx.Trigger asChild>
          <div role="option" aria-selected={isSel} data-path={e.path} tabIndex={-1} {...rowDnd(e)}
            onClick={(ev) => clickRow(ev, e, i)} onDoubleClick={() => openEntry(e)}
            className={clsx('group grid h-[56px] cursor-default select-none grid-cols-[44px_minmax(0,1fr)_44px] items-center gap-1 border-b border-line/60 pl-1 pr-1 sm:h-[52px] sm:grid-cols-[40px_minmax(0,1fr)_160px_100px_36px] sm:gap-3 sm:px-4',
              isSel ? 'bg-primary-soft/70' : 'hover:bg-surface-2/60', cursor === i && 'ring-1 ring-inset ring-primary/40', dropTarget === e.path && 'bg-primary-soft ring-2 ring-inset ring-primary')}>
            <label className="flex h-full cursor-pointer items-center justify-center" onClick={(ev) => ev.stopPropagation()}>
              <input type="checkbox" aria-label={`Select ${e.name}`} checked={isSel} onChange={() => toggleRow(e, i)} className="h-[20px] w-[20px]" />
            </label>
            <div className="flex min-w-0 items-center gap-3">
              {e.is_dir ? <FolderGlyph size={24} /> : <ExtBadge e={e} />}
              <div className="min-w-0"><span className="block truncate text-sm font-medium">{e.name}</span>
                <span className="block truncate text-xs text-muted sm:hidden">{e.is_dir ? 'Folder' : bytes(e.size)} · {date(e.mtime, { short: true })}</span></div>
            </div>
            <span className="hidden text-[13px] text-muted sm:block">{date(e.mtime)}</span>
            <span className="hidden text-right text-[13px] text-muted sm:block">{e.is_dir ? '—' : bytes(e.size)}</span>
            <Dropdown.Root>
              <Dropdown.Trigger asChild><button aria-label={`Actions for ${e.name}`} onClick={(ev) => ev.stopPropagation()} className="flex h-11 w-11 items-center justify-center rounded-lg text-muted opacity-70 hover:bg-surface-2 hover:opacity-100 group-hover:opacity-100 sm:h-8 sm:w-8"><MoreVertical className="h-4 w-4" /></button></Dropdown.Trigger>
              <Dropdown.Portal><Dropdown.Content align="end" onClick={(ev) => ev.stopPropagation()} onDoubleClick={(ev) => ev.stopPropagation()} className="z-50 min-w-52 animate-in rounded-xl border border-line bg-surface p-1 shadow-pop"><ActionItems Item={Dropdown.Item as never} Sep={Dropdown.Separator as never} es={targets(e)} writable={writable} act={act} /></Dropdown.Content></Dropdown.Portal>
            </Dropdown.Root>
          </div>
        </Ctx.Trigger>
        <Ctx.Portal><Ctx.Content onClick={(ev) => ev.stopPropagation()} onDoubleClick={(ev) => ev.stopPropagation()} className="z-50 min-w-52 animate-in rounded-xl border border-line bg-surface p-1 shadow-pop"><ActionItems Item={Ctx.Item} Sep={Ctx.Separator} es={targets(e)} writable={writable} act={act} /></Ctx.Content></Ctx.Portal>
      </Ctx.Root>
    )
  }

  const gridCard = (e: Entry, i: number) => {
    const isSel = sel.has(e.path)
    return (
      <Ctx.Root key={e.path} onOpenChange={(o) => { if (o && !sel.has(e.path)) { setSel(new Set([e.path])); setAnchor(i) } }}>
        <Ctx.Trigger asChild>
          <div role="option" aria-selected={isSel} data-path={e.path} {...rowDnd(e)} onClick={(ev) => clickRow(ev, e, i)} onDoubleClick={() => openEntry(e)}
            className={clsx('group relative flex cursor-default select-none flex-col overflow-hidden rounded-xl border bg-surface', isSel ? 'border-primary ring-2 ring-primary/40' : 'border-line hover:border-line-strong', dropTarget === e.path && 'ring-2 ring-primary', cursor === i && !isSel && 'ring-1 ring-primary/40')}>
            <div className="h-[130px] w-full overflow-hidden bg-surface-2/60"><Thumb e={e} className="h-full w-full" /></div>
            <label className="absolute left-0 top-0 flex h-11 w-11 cursor-pointer items-center justify-center" onClick={(ev) => ev.stopPropagation()}><input type="checkbox" aria-label={`Select ${e.name}`} checked={isSel} onChange={() => toggleRow(e, i)} className={clsx('h-[20px] w-[20px] rounded', !isSel && 'opacity-0 focus:opacity-100 group-hover:opacity-100 coarse:opacity-100')} /></label>
            <div className="flex min-w-0 flex-col gap-0.5 px-3 py-2.5"><span className="truncate text-sm font-medium">{e.name}</span><span className="truncate text-xs text-muted">{e.is_dir ? 'Folder' : bytes(e.size)} · {date(e.mtime, { short: true })}</span></div>
          </div>
        </Ctx.Trigger>
        <Ctx.Portal><Ctx.Content onClick={(ev) => ev.stopPropagation()} onDoubleClick={(ev) => ev.stopPropagation()} className="z-50 min-w-52 animate-in rounded-xl border border-line bg-surface p-1 shadow-pop"><ActionItems Item={Ctx.Item} Sep={Ctx.Separator} es={targets(e)} writable={writable} act={act} /></Ctx.Content></Ctx.Portal>
      </Ctx.Root>
    )
  }

  const err = data.error as (Error & { status?: number }) | null

  return (
    <div className="flex h-full flex-col short:h-[480px]"
      onDragOver={(ev) => { if (ev.dataTransfer.types.includes('Files') && writable) { ev.preventDefault(); setFileDrag(true) } }}
      onDragLeave={(ev) => { if (ev.currentTarget === ev.target || !ev.currentTarget.contains(ev.relatedTarget as Node)) setFileDrag(false) }}
      onDrop={(ev) => { setFileDrag(false); if (ev.dataTransfer.types.includes('Files') && writable) { ev.preventDefault(); void dropPaths(path, ev.dataTransfer) } }}>
      <div className="flex flex-wrap items-center gap-3 px-4 pb-3 pt-5 md:px-8">
        {isRoot ? <h1 className="text-xl font-semibold tracking-tight">Drives</h1> : <Breadcrumbs path={path} onDropTo={(d, dt) => void dropPaths(d, dt)} />}
        {meta && !isRoot && !writable && <Badge tone="warn"><Lock className="h-3 w-3" />Read-only</Badge>}
        {!isRoot && (
          <div className="ml-auto flex flex-wrap items-center gap-2">
            {meta?.total != null && meta.total >= 0 && <span className="mr-1 hidden text-xs text-muted sm:block">{meta.total.toLocaleString()} {meta.total === 1 ? 'item' : 'items'}</span>}
            <Select aria-label="Filter by type" value={kind} onChange={(e) => setParam('type', e.target.value === 'all' ? null : e.target.value)} className="h-9 w-auto text-[13px]">{FILTERS.map(([v, l]) => <option key={v} value={v}>{l}</option>)}</Select>
            <Select aria-label="Sort by" value={`${sort}:${order}`} onChange={(e) => { const [s, o] = e.target.value.split(':'); setSort(s as never, o as never) }} className="h-9 w-auto text-[13px]">
              <option value="name:asc">Name A–Z</option><option value="name:desc">Name Z–A</option><option value="mtime:desc">Newest first</option><option value="mtime:asc">Oldest first</option><option value="size:desc">Largest first</option><option value="size:asc">Smallest first</option>
            </Select>
            {writable && <Button icon={<FolderPlus className="h-4 w-4" />} onClick={() => setDlg({ type: 'mkdir' })}>New folder</Button>}
            {writable && (
              <Dropdown.Root>
                <Dropdown.Trigger asChild><Button icon={<FilePlus2 className="h-4 w-4" />}>New document</Button></Dropdown.Trigger>
                <Dropdown.Portal>
                  <Dropdown.Content align="end" sideOffset={6} className="z-50 min-w-56 animate-in rounded-xl border border-line bg-surface p-1 shadow-pop">
                    {([['docx', 'Word document', '.docx'], ['md', 'Markdown', '.md'], ['txt', 'Plain text', '.txt']] as const).map(([ext, label, e]) => (
                      <Dropdown.Item key={ext} onSelect={() => setTimeout(() => setDlg({ type: 'newdoc', ext }), 40)} className="flex cursor-pointer select-none items-center justify-between gap-6 rounded-lg px-3 py-2 text-sm outline-none data-[highlighted]:bg-surface-2"><span>{label}</span><span className="text-xs text-muted">{e}</span></Dropdown.Item>
                    ))}
                  </Dropdown.Content>
                </Dropdown.Portal>
              </Dropdown.Root>
            )}
            <div role="group" aria-label="View" className="flex overflow-hidden rounded-lg border border-line-strong bg-surface">
              <button aria-label="List view" aria-pressed={view === 'list'} onClick={() => setView('list')} className={clsx('flex h-[34px] w-10 items-center justify-center', view === 'list' ? 'bg-primary-soft text-primary-ink' : 'text-muted')}><List className="h-[18px] w-[18px]" /></button>
              <button aria-label="Grid view" aria-pressed={view === 'grid'} onClick={() => setView('grid')} className={clsx('flex h-[34px] w-10 items-center justify-center', view === 'grid' ? 'bg-primary-soft text-primary-ink' : 'text-muted')}><LayoutGrid className="h-[18px] w-[18px]" /></button>
            </div>
          </div>
        )}
      </div>

      {sel.size > 0 && !isRoot && (
        <div className="mx-4 flex flex-wrap items-center gap-2 rounded-t-xl border border-primary-line bg-primary-soft px-4 py-2 text-[13px] font-semibold text-primary-ink md:mx-8" role="toolbar" aria-label="Selection actions">
          <button aria-label="Clear selection" onClick={() => setSel(new Set())} className="rounded p-0.5 hover:bg-primary-line/40"><X className="h-4 w-4" /></button>
          <span>{sel.size} selected</span>
          <div className="ml-auto flex flex-wrap gap-1.5">
            {selected.length === 1 && <Button variant="soft" size="sm" onClick={() => act.share(selected[0])}>Share</Button>}
            <Button variant="soft" size="sm" onClick={() => act.download(selected)}>Download</Button>
            {selected.length === 1 && writable && <Button variant="soft" size="sm" onClick={() => act.rename(selected[0])}>Rename</Button>}
            {writable && <Button variant="soft" size="sm" onClick={() => act.move(selected)}>Move</Button>}
            <Button variant="soft" size="sm" onClick={() => act.copy(selected)}>Copy</Button>
            {writable && <Button variant="danger" size="sm" onClick={() => act.del(selected)}>Delete</Button>}
          </div>
        </div>
      )}

      {isRoot ? (
        <div className="px-4 pb-8 md:px-8">
          {data.isLoading ? <div className="flex justify-center py-16"><Spinner /></div> : driveCards.length === 0 ? <Empty title="No drives available">Ask an administrator to grant you access to a drive.</Empty> :
            <div className="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
              {driveCards.map((d) => (
                <a key={d.path} href={filesUrl(d.path)} onClick={(e) => { e.preventDefault(); nav(filesUrl(d.path)) }} className="flex items-center gap-4 rounded-xl border border-line bg-surface p-5 hover:border-line-strong hover:shadow-sm">
                  <FolderGlyph size={32} drive /><div className="min-w-0"><div className="truncate text-base font-semibold">{d.name}</div><div className="text-xs text-muted">{(d as { read_only?: boolean }).read_only ? 'Read-only drive' : 'Drive'}</div></div>
                </a>
              ))}
            </div>}
        </div>
      ) : (
        <div className={clsx('relative mx-4 mb-4 flex min-h-0 flex-1 flex-col overflow-hidden border border-line bg-surface md:mx-8', sel.size > 0 ? 'rounded-b-xl border-t-0' : 'rounded-xl')}>
          {view === 'list' && (
            <div className="hidden grid-cols-[40px_minmax(0,1fr)_160px_100px_36px] items-center gap-3 border-b border-line bg-bg px-4 py-2.5 text-xs font-semibold text-muted sm:grid" role="presentation">
              <input type="checkbox" aria-label="Select all" checked={items.length > 0 && sel.size === items.length} onChange={(e) => setSel(e.target.checked ? new Set(items.map((i) => i.path)) : new Set())} className="h-[18px] w-[18px]" />
              <button className="flex items-center gap-1 text-left hover:text-fg" onClick={() => setSort('name')}>Name {sortIcon('name')}</button>
              <button className="flex items-center gap-1 text-left hover:text-fg" onClick={() => setSort('mtime', sort === 'mtime' ? undefined : 'desc')}>Modified {sortIcon('mtime')}</button>
              <button className="flex items-center justify-end gap-1 hover:text-fg" onClick={() => setSort('size', sort === 'size' ? undefined : 'desc')}>Size {sortIcon('size')}</button>
              <span />
            </div>
          )}
          <div ref={scrollRef} className="min-h-0 flex-1 overflow-y-auto" role="listbox" aria-multiselectable aria-label={`Contents of ${meta?.name ?? 'folder'}`}>
            {data.isLoading ? (
              <div>{Array.from({ length: 8 }).map((_, i) => <div key={i} className="flex h-[52px] items-center gap-3 border-b border-line/60 px-4"><div className="skeleton h-5 w-5 rounded" /><div className="skeleton h-6 w-9 rounded-md" /><div className="skeleton h-4 w-48 rounded" /></div>)}</div>
            ) : err ? (
              <div className="p-6"><ErrorNote error={err} /></div>
            ) : items.length === 0 ? (
              <Empty icon={<UploadCloud className="h-6 w-6" />} title={q || kind !== 'all' ? 'Nothing matches that filter' : 'This folder is empty'}>
                {q || kind !== 'all' ? 'Try a different filter.' : writable ? 'Drag files here, or use Upload.' : 'There’s nothing here yet.'}
              </Empty>
            ) : (
              <div style={{ height: virt.getTotalSize(), position: 'relative' }}>
                {vItems.map((vr) => (
                  <div key={vr.key} className={view === 'grid' ? 'grid gap-4 p-4 pb-0' : ''}
                    style={{ position: 'absolute', top: 0, left: 0, width: '100%', height: vr.size, transform: `translateY(${vr.start}px)`, ...(view === 'grid' ? { gridTemplateColumns: `repeat(${cols}, minmax(0, 1fr))` } : {}) }}>
                    {items.slice(vr.index * cols, vr.index * cols + cols).map((e, j) => (view === 'grid' ? gridCard(e, vr.index * cols + j) : listRow(e, vr.index * cols + j)))}
                  </div>
                ))}
              </div>
            )}
            {data.isFetchingNextPage && <div className="flex justify-center py-3"><Spinner /></div>}
          </div>
          {fileDrag && (
            <div className="pointer-events-none absolute inset-0 z-10 flex flex-col items-center justify-center gap-2 rounded-xl border-2 border-dashed border-primary bg-primary-soft/80 text-primary-ink" aria-hidden>
              <UploadCloud className="h-10 w-10" /><div className="text-base font-semibold">Drop to upload to “{meta?.name}”</div>
            </div>
          )}
        </div>
      )}

      <PromptDialog key={dlg?.type === 'newdoc' ? dlg.ext : 'nd'} open={dlg?.type === 'newdoc'} onOpenChange={(b) => !b && setDlg(null)} title="New document" label="Name" initial={dlg?.type === 'newdoc' ? `Untitled.${dlg.ext}` : ''} submit="Create" select
        onSubmit={async (v) => { const ext = (dlg as { ext: string }).ext; const name = /\.(docx|md|markdown|txt|text)$/i.test(v) ? v : `${v}.${ext}`; const r = await api.post<{ path: string }>('/docs/new', { path: joinPath(path, name) }); ops.refresh(); nav(editUrl(r.path)) }} />
      <PromptDialog open={dlg?.type === 'mkdir'} onOpenChange={(b) => !b && setDlg(null)} title="New folder" label="Folder name" initial="Untitled folder" submit="Create" select onSubmit={(v) => ops.mkdir(joinPath(path, v))} />
      <PromptDialog key={dlg?.type === 'rename' ? dlg.e.path : 'r'} open={dlg?.type === 'rename'} onOpenChange={(b) => !b && setDlg(null)} title="Rename" label="Name" initial={dlg?.type === 'rename' ? dlg.e.name : ''} select onSubmit={(v) => ops.rename((dlg as { e: Entry }).e.path, v)} />
      <FolderPicker open={dlg?.type === 'move' || dlg?.type === 'copy'} onOpenChange={(b) => !b && setDlg(null)} title={dlg?.type === 'copy' ? 'Copy to…' : 'Move to…'} confirm={dlg?.type === 'copy' ? 'Copy here' : 'Move here'} startAt={path}
        exclude={dlg?.type === 'move' ? (dlg.es.filter((e) => e.is_dir).map((e) => e.path)) : []} onPick={async (dest) => { const es = (dlg as { es: Entry[] }).es; if (dlg?.type === 'copy') await ops.copy(es.map((e) => e.path), dest); else await ops.move(es.map((e) => e.path), dest); setSel(new Set()) }} />
      <ShareDialog path={dlg?.type === 'share' ? dlg.e.path : null} isDir={dlg?.type === 'share' ? dlg.e.is_dir : false} onClose={() => setDlg(null)} />
      <PreviewDialog path={previewPath} siblings={items} onEdit={(e) => nav(editUrl(e.path))} onClose={() => setParam('preview', null)} onNavigate={(p) => setParam('preview', p)}
        onShare={(e) => { setParam('preview', null); setDlg({ type: 'share', e }) }} onReveal={(e) => { setParam('preview', null); const el = document.querySelector(`[data-path="${CSS.escape(e.path)}"]`); el?.scrollIntoView({ block: 'center' }); setSel(new Set([e.path])) }} />
    </div>
  )
}
