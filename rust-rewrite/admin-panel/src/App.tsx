import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { BrowserRouter, Routes, Route, Navigate } from 'react-router-dom'
import Shell from './components/layout/Shell'
import Login from './pages/Login'
import { useAuth } from './hooks/useAuth'
import { lazy, Suspense } from 'react'

const Dashboard = lazy(() => import('./pages/Dashboard'))
const Contracts = lazy(() => import('./pages/Contracts'))
const Tokens = lazy(() => import('./pages/Tokens'))
const Jobs = lazy(() => import('./pages/Jobs'))
const SystemInfo = lazy(() => import('./pages/SystemInfo'))
const SafeLookup = lazy(() => import('./pages/SafeLookup'))

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      retry: 1,
      refetchOnWindowFocus: false,
    },
  },
})

function PageLoader() {
  return (
    <div className="flex items-center justify-center py-16">
      <p className="text-sm text-text-secondary">Loading...</p>
    </div>
  )
}

function RequireAuth() {
  const { isAuthenticated } = useAuth()
  if (!isAuthenticated) {
    return <Navigate to="/login" replace />
  }
  return <Shell />
}

function LoginGuard() {
  const { isAuthenticated } = useAuth()
  if (isAuthenticated) {
    return <Navigate to="/" replace />
  }
  return <Login />
}

export default function App() {
  return (
    <QueryClientProvider client={queryClient}>
      <BrowserRouter>
        <Suspense fallback={<PageLoader />}>
          <Routes>
            <Route path="/login" element={<LoginGuard />} />
            <Route element={<RequireAuth />}>
              <Route path="/" element={<Dashboard />} />
              <Route path="/contracts" element={<Contracts />} />
              <Route path="/tokens" element={<Tokens />} />
              <Route path="/jobs" element={<Jobs />} />
              <Route path="/safe" element={<SafeLookup />} />
              <Route path="/system" element={<SystemInfo />} />
            </Route>
            <Route path="*" element={<Navigate to="/" replace />} />
          </Routes>
        </Suspense>
      </BrowserRouter>
    </QueryClientProvider>
  )
}
