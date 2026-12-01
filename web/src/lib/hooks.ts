import { useInfiniteQuery, useQuery } from '@tanstack/react-query'
import { useEffect, useState } from 'react'
import { api, setCsrf } from './api'
import type { IndexStatus, ListResponse, Me } from './types'

export function useMe() {
  const q = useQuery({
    queryKey: ['me'],
    queryFn: async () => { const m = await api.get<Me>('/auth/me'); setCsrf(m.csrf); return m },
    retry: false, staleTime: 30_000,
  })
  return q
}

export function useIndexStatus(enabled = true) {
  return useQuery({ queryKey: ['index-status'], queryFn: () => api.get<IndexStatus>('/index/status'), refetchInterval: 4000, enabled })
}

export function useFolder(path: string, sort: string, order: string, q: string, kind: string) {
  return useInfiniteQuery({
    queryKey: ['files', path, sort, order, q, kind],
    queryFn: ({ pageParam }) => api.get<ListResponse>('/files', { path, sort, order, q, type: kind === 'all' ? undefined : kind, cursor: pageParam || undefined, limit: 500 }),
    initialPageParam: '' as string,
    getNextPageParam: (last) => last.next_cursor ?? undefined,
  })
}

export function useDebounced<T>(v: T, ms = 200): T {
  const [d, setD] = useState(v)
  useEffect(() => { const t = setTimeout(() => setD(v), ms); return () => clearTimeout(t) }, [v, ms])
  return d
}

export function useMedia(query: string) {
  const [m, setM] = useState(() => matchMedia(query).matches)
  useEffect(() => {
    const mq = matchMedia(query)
    const f = () => setM(mq.matches)
    mq.addEventListener('change', f)
    return () => mq.removeEventListener('change', f)
  }, [query])
  return m
}

export function useHotkey(key: string, fn: (e: KeyboardEvent) => void, opts: { meta?: boolean; allowInInput?: boolean } = {}) {
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      const t = e.target as HTMLElement | null
      const typing = !!t && (t.tagName === 'INPUT' || t.tagName === 'TEXTAREA' || t.tagName === 'SELECT' || t.isContentEditable)
      if (typing && !opts.allowInInput) return
      if (e.key.toLowerCase() !== key.toLowerCase()) return
      if (!!opts.meta !== (e.metaKey || e.ctrlKey)) return
      if (!opts.meta && (e.altKey)) return
      fn(e)
    }
    window.addEventListener('keydown', h)
    return () => window.removeEventListener('keydown', h)
  })
}
