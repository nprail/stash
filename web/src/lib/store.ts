import { create } from 'zustand'
import { persist } from 'zustand/middleware'

export type Theme = 'system' | 'light' | 'dark'
interface UiState {
  theme: Theme
  view: 'list' | 'grid'
  sort: 'name' | 'mtime' | 'size'
  order: 'asc' | 'desc'
  setTheme: (t: Theme) => void
  setView: (v: 'list' | 'grid') => void
  setSort: (s: UiState['sort'], o?: UiState['order']) => void
}

export function applyTheme(t: Theme) {
  const dark = t === 'dark' || (t === 'system' && matchMedia('(prefers-color-scheme: dark)').matches)
  document.documentElement.classList.toggle('dark', dark)
}

export const useUi = create<UiState>()(
  persist(
    (set, get) => ({
      theme: 'system', view: 'list', sort: 'name', order: 'asc',
      setTheme: (theme) => { applyTheme(theme); set({ theme }) },
      setView: (view) => set({ view }),
      setSort: (sort, order) => set({ sort, order: order ?? (get().sort === sort && get().order === 'asc' ? 'desc' : 'asc') }),
    }),
    { name: 'stash-ui' },
  ),
)

interface Toast { id: number; msg: string; kind: 'info' | 'error' | 'ok' }
export const useToasts = create<{ items: Toast[]; push: (msg: string, kind?: Toast['kind']) => void; dismiss: (id: number) => void }>((set) => ({
  items: [],
  push: (msg, kind = 'info') => {
    const id = Date.now() + Math.random()
    set((s) => ({ items: [...s.items, { id, msg, kind }] }))
    setTimeout(() => set((s) => ({ items: s.items.filter((t) => t.id !== id) })), kind === 'error' ? 7000 : 3500)
  },
  dismiss: (id) => set((s) => ({ items: s.items.filter((t) => t.id !== id) })),
}))
export const toast = (msg: string, kind: Toast['kind'] = 'info') => useToasts.getState().push(msg, kind)

export const useShell = create<{ sidebar: boolean; setSidebar: (b: boolean) => void; help: boolean; setHelp: (b: boolean) => void; account: boolean; setAccount: (b: boolean) => void }>((set) => ({
  sidebar: false, setSidebar: (sidebar) => set({ sidebar }), help: false, setHelp: (help) => set({ help }), account: false, setAccount: (account) => set({ account }),
}))
