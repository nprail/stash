import { useQuery } from '@tanstack/react-query'
import { lazy, Suspense, useEffect } from 'react'
import { Navigate, Outlet, Route, Routes, useLocation, useNavigate } from 'react-router-dom'
import { Toaster } from '@/components/Toaster'
import { Spinner } from '@/components/ui'
import { api } from '@/lib/api'
import { useMe } from '@/lib/hooks'
import { queryClient } from '@/lib/queryClient'
import { AdminPage } from '@/features/admin/AdminPage'
import { BrowserPage } from '@/features/browser/BrowserPage'
import { RecentPage, SharedLinksPage, SharedWithMePage, TrashPage } from '@/features/browser/OtherPages'
import { SearchPage } from '@/features/search/SearchPage'
import { PublicSharePage } from '@/features/shares/PublicSharePage'
import { AppSignInPage, LoginPage, SetupPage } from './AuthPages'
import { Layout } from './Layout'

const EditorPage = lazy(() => import('@/features/editor/EditorPage'))

function RequireAuth() {
  const me = useMe()
  const loc = useLocation()
  const nav = useNavigate()
  const status = useQuery({ queryKey: ['auth-status'], queryFn: () => api.get<{ needs_setup: boolean }>('/auth/status'), enabled: me.isError })
  useEffect(() => {
    const h = () => { queryClient.removeQueries({ queryKey: ['me'] }); nav('/login', { replace: true }) }
    addEventListener('stash:unauthorized', h)
    return () => removeEventListener('stash:unauthorized', h)
  }, [nav])
  if (me.isLoading || (me.isError && status.isLoading)) return <div className="flex h-full items-center justify-center"><Spinner className="h-7 w-7" /></div>
  if (me.isError) return <Navigate to={status.data?.needs_setup ? '/setup' : '/login'} state={{ from: loc.pathname + loc.search }} replace />
  return <Layout />
}

function Home() { return <Navigate to="/files" replace /> }
function NotFound() { return <div className="p-10 text-center text-muted">Page not found.</div> }

export function App() {
  return (
    <>
      <Routes>
        <Route path="/login" element={<LoginPage />} />
        <Route path="/setup" element={<SetupPage />} />
        <Route path="/app-signin" element={<AppSignInPage />} />
        <Route path="/s/:token" element={<PublicSharePage />} />
        <Route element={<RequireAuth />}>
          <Route path="/" element={<Home />} />
          <Route path="/files/*" element={<BrowserPage />} />
          <Route path="/edit/*" element={<Suspense fallback={<div className="flex h-full items-center justify-center"><Spinner className="h-7 w-7" /></div>}><EditorPage /></Suspense>} />
          <Route path="/search" element={<SearchPage />} />
          <Route path="/shared" element={<SharedLinksPage />} />
          <Route path="/shared-with-me" element={<SharedWithMePage />} />
          <Route path="/recent" element={<RecentPage />} />
          <Route path="/trash" element={<TrashPage />} />
          <Route path="/admin" element={<Navigate to="/admin/index" replace />} />
          <Route path="/admin/:tab" element={<AdminPage />} />
          <Route path="*" element={<NotFound />} />
        </Route>
      </Routes>
      <Toaster />
      <Outlet />
    </>
  )
}
