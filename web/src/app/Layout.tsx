import * as Dropdown from '@radix-ui/react-dropdown-menu'
import clsx from 'clsx'
import { BookOpen, Clock, FolderOpen, HardDrive, Keyboard, Link2, LogOut, Menu, Monitor, Moon, Settings, Sun, Trash2, Upload, UserCog, Users, Layers, FilePlus2, FolderUp } from 'lucide-react'
import { useEffect, useRef } from 'react'
import { Link, NavLink, Outlet, useLocation, useNavigate } from 'react-router-dom'
import { Progress } from '@/components/ui'
import { api } from '@/lib/api'
import { bytes } from '@/lib/format'
import { useIndexStatus, useMe } from '@/lib/hooks'
import { queryClient } from '@/lib/queryClient'
import { toast, useShell, useUi } from '@/lib/store'
import { useUploads } from '@/lib/uploads'
import { UploadPanel } from '@/features/uploads/UploadPanel'
import { AccountDialog, ShortcutsDialog } from './Dialogs'
import { Omnibox } from '@/features/search/Omnibox'
import { crumbs } from '@/lib/files'

const nav = [
  { to: '/files', label: 'My files', icon: FolderOpen },
  { to: '/shared-with-me', label: 'Shared with me', icon: Users },
  { to: '/shared', label: 'Shared links', icon: Link2 },
  { to: '/recent', label: 'Recent', icon: Clock },
  { to: '/trash', label: 'Trash', icon: Trash2 },
]

function Sidebar() {
  const me = useMe().data!
  const st = useIndexStatus()
  const { setSidebar } = useShell()
  const drives = (st.data?.roots ?? []) as { name: string; path?: string; read_only: boolean }[]
  const d = st.data
  const diskFrac = d && d.disk_total ? d.disk_used / d.disk_total : 0
  const loc = useLocation()
  const link = (active: boolean) => clsx('flex h-10 items-center gap-3 rounded-lg px-3 text-sm', active ? 'bg-primary-soft font-semibold text-primary-ink' : 'font-medium text-fg-2 hover:bg-surface-2')
  return (
    <aside className="flex h-full w-full flex-col gap-6 overflow-y-auto border-r border-line bg-surface px-4 py-5">
      <Link to="/files" onClick={() => setSidebar(false)} className="flex items-center gap-2.5 px-2">
        <div className="flex h-[30px] w-[30px] items-center justify-center rounded-lg bg-primary"><Layers className="h-[18px] w-[18px] text-white" aria-hidden /></div>
        <span className="text-lg font-bold tracking-tight">Stash</span>
      </Link>
      <nav aria-label="Main" className="flex flex-col gap-0.5">
        {nav.map((n) => (
          <NavLink key={n.to} to={n.to} onClick={() => setSidebar(false)} className={({ isActive }) => link(isActive && (n.to !== '/files' || !loc.pathname.startsWith('/files/__')))}>
            <n.icon className="h-[18px] w-[18px]" aria-hidden />{n.label}
          </NavLink>
        ))}
      </nav>
      <div className="flex flex-col gap-1.5">
        <div className="px-3 text-[11px] font-semibold uppercase tracking-wider text-muted">Drives</div>
        {drives.length === 0 && <div className="px-3 text-xs text-muted">No drives</div>}
        {drives.map((r) => {
          const active = crumbs(loc.pathname.replace(/^\/files/, ''))[0]?.name === r.name && loc.pathname.startsWith('/files')
          return (
            <Link key={r.name} to={`/files/${encodeURIComponent(r.name)}`} onClick={() => setSidebar(false)} className={clsx('flex flex-col gap-0.5 rounded-lg px-3 py-2 hover:bg-surface-2', active && 'bg-surface-2')}>
              <span className="flex items-center gap-2 text-sm font-medium"><HardDrive className="h-4 w-4 text-muted" aria-hidden />{r.name}</span>
              <span className="truncate pl-6 text-xs text-muted">{r.path ?? ''}{r.path && r.read_only ? ' · ' : ''}{r.read_only ? 'read-only' : ''}</span>
            </Link>
          )
        })}
      </div>
      <div className="mt-auto flex flex-col gap-4 px-1">
        <div className="flex flex-col gap-1.5">
          <div className="flex justify-between text-xs text-muted"><span>Disk</span><span>{d?.disk_total ? `${bytes(d.disk_used)} of ${bytes(d.disk_total)}` : '—'}</span></div>
          <Progress value={diskFrac} />
        </div>
        {me.semantic && (
          <div className="flex flex-col gap-1.5" title={d ? `${d.embedded?.toLocaleString?.() ?? 0} chunks embedded` : ''}>
            <div className="flex justify-between text-xs text-muted"><span>AI index</span><span>{d ? (d.queue > 0 ? `${Math.round(d.progress * 100)}% · ${d.queue.toLocaleString()} left` : d.state === 'paused' ? 'Paused' : 'Up to date') : '—'}</span></div>
            <Progress value={d?.progress ?? 0} tone="teal" />
          </div>
        )}
        {me.user.role === 'admin' && (
          <NavLink to="/admin/index" onClick={() => setSidebar(false)} className={({ isActive }) => clsx('flex h-9 items-center gap-2.5 rounded-lg px-2 text-[13px] font-medium', isActive ? 'bg-primary-soft text-primary-ink' : 'text-fg-2 hover:bg-surface-2')}>
            <Settings className="h-4 w-4" aria-hidden />Admin settings
          </NavLink>
        )}
      </div>
    </aside>
  )
}

function currentFolder(pathname: string): string | null {
  if (!pathname.startsWith('/files')) return null
  const p = decodeURIComponent(pathname.replace(/^\/files/, '')) || '/'
  return p === '/' ? null : p
}

function UploadMenu() {
  const loc = useLocation()
  const files = useRef<HTMLInputElement>(null)
  const folder = useRef<HTMLInputElement>(null)
  const dest = currentFolder(loc.pathname)
  const enqueue = useUploads((s) => s.enqueue)
  const go = (list: FileList | null, rel: boolean) => {
    if (!list || !list.length) return
    if (!dest) { toast('Open a folder first, then upload into it.', 'error'); return }
    enqueue(Array.from(list).map((f) => ({ file: f, dest: `${dest}/${rel ? ((f as File & { webkitRelativePath?: string }).webkitRelativePath || f.name) : f.name}` })))
  }
  return (
    <>
      <input ref={files} type="file" multiple hidden onChange={(e) => { go(e.target.files, false); e.target.value = '' }} />
      <input ref={folder} type="file" hidden {...({ webkitdirectory: '', directory: '' } as object)} onChange={(e) => { go(e.target.files, true); e.target.value = '' }} />
      <Dropdown.Root>
        <Dropdown.Trigger asChild>
          <button className="inline-flex h-11 items-center gap-2 rounded-xl bg-primary px-[18px] text-sm font-semibold text-primary-fg hover:brightness-110">
            <Upload className="h-[18px] w-[18px]" aria-hidden /><span className="hidden sm:inline">Upload</span>
          </button>
        </Dropdown.Trigger>
        <Dropdown.Portal>
          <Dropdown.Content align="end" sideOffset={6} className="z-50 min-w-48 animate-in rounded-xl border border-line bg-surface p-1 shadow-pop">
            <MenuItem onSelect={() => files.current?.click()} icon={<FilePlus2 className="h-4 w-4" />}>Upload files</MenuItem>
            <MenuItem onSelect={() => folder.current?.click()} icon={<FolderUp className="h-4 w-4" />}>Upload folder</MenuItem>
          </Dropdown.Content>
        </Dropdown.Portal>
      </Dropdown.Root>
    </>
  )
}

export function MenuItem({ children, icon, onSelect, danger }: { children: React.ReactNode; icon?: React.ReactNode; onSelect?: () => void; danger?: boolean }) {
  return (
    <Dropdown.Item onSelect={onSelect} className={clsx('flex cursor-pointer select-none items-center gap-2.5 rounded-lg px-3 py-2 coarse:py-3 text-sm outline-none data-[highlighted]:bg-surface-2', danger ? 'text-danger' : 'text-fg')}>
      {icon}{children}
    </Dropdown.Item>
  )
}

function UserMenu() {
  const me = useMe().data!
  const { theme, setTheme } = useUi()
  const { setHelp, setAccount } = useShell()
  const navigate = useNavigate()
  const logout = async () => {
    try { await api.post('/auth/logout') } catch { /* already out */ }
    queryClient.clear()
    navigate('/login', { replace: true })
  }
  const initial = me.user.name.slice(0, 1).toUpperCase()
  return (
    <Dropdown.Root>
      <Dropdown.Trigger asChild>
        <button aria-label={`Signed in as ${me.user.name}`} className="flex h-10 w-10 items-center justify-center rounded-full bg-surface-2 text-sm font-semibold text-fg-2 hover:ring-2 hover:ring-line-strong">{initial}</button>
      </Dropdown.Trigger>
      <Dropdown.Portal>
        <Dropdown.Content align="end" sideOffset={8} className="z-50 min-w-56 animate-in rounded-xl border border-line bg-surface p-1 shadow-pop">
          <div className="px-3 py-2"><div className="text-sm font-semibold">{me.user.name}</div><div className="text-xs capitalize text-muted">{me.user.role}</div></div>
          <Dropdown.Separator className="my-1 h-px bg-line" />
          <MenuItem icon={<UserCog className="h-4 w-4" />} onSelect={() => setAccount(true)}>Account & security</MenuItem>
          <MenuItem icon={<Keyboard className="h-4 w-4" />} onSelect={() => setHelp(true)}>Keyboard shortcuts</MenuItem>
          <a href="/api/docs" target="_blank" rel="noreferrer"><MenuItem icon={<BookOpen className="h-4 w-4" />}>API documentation</MenuItem></a>
          <Dropdown.Separator className="my-1 h-px bg-line" />
          <div className="flex items-center gap-1 px-2 py-1" role="group" aria-label="Theme">
            {([['system', Monitor], ['light', Sun], ['dark', Moon]] as const).map(([t, Icon]) => (
              <button key={t} aria-label={`${t} theme`} aria-pressed={theme === t} onClick={(e) => { e.preventDefault(); setTheme(t) }}
                className={clsx('flex h-8 flex-1 items-center justify-center rounded-md', theme === t ? 'bg-primary-soft text-primary-ink' : 'text-muted hover:bg-surface-2')}><Icon className="h-4 w-4" /></button>
            ))}
          </div>
          <Dropdown.Separator className="my-1 h-px bg-line" />
          <MenuItem icon={<LogOut className="h-4 w-4" />} onSelect={logout}>Sign out</MenuItem>
        </Dropdown.Content>
      </Dropdown.Portal>
    </Dropdown.Root>
  )
}

export function Layout() {
  const { sidebar, setSidebar, help, setHelp, account, setAccount } = useShell()
  const loc = useLocation()
  useEffect(() => { setSidebar(false) }, [loc.pathname, setSidebar])
  return (
    <div className="flex h-full">
      <div className="hidden w-[264px] shrink-0 md:block"><Sidebar /></div>
      {sidebar && (
        <div className="fixed inset-0 z-40 md:hidden">
          <div className="absolute inset-0 bg-black/40" onClick={() => setSidebar(false)} />
          <div className="absolute inset-y-0 left-0 w-[280px] animate-in shadow-pop"><Sidebar /></div>
        </div>
      )}
      <div className="flex min-w-0 flex-1 flex-col">
        <header className="flex items-center gap-3 border-b border-line bg-surface px-4 py-3 md:px-8">
          <button aria-label="Open menu" className="rounded-lg p-2 text-fg-2 hover:bg-surface-2 md:hidden" onClick={() => setSidebar(true)}><Menu className="h-5 w-5" /></button>
          <Omnibox />
          <div className="ml-auto flex items-center gap-3"><UploadMenu /><UserMenu /></div>
        </header>
        <main className="relative min-h-0 flex-1 overflow-y-auto"><Outlet /></main>
      </div>
      <UploadPanel />
      <ShortcutsDialog open={help} onOpenChange={setHelp} />
      <AccountDialog open={account} onOpenChange={setAccount} />
    </div>
  )
}
