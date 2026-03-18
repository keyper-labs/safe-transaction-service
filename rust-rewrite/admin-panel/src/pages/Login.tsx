import { useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { Loader2 } from 'lucide-react'
import { useAuth } from '../hooks/useAuth'
import { adminFetch, getApiBaseUrl, ApiError } from '../api/client'
import { useKeyboardShortcuts } from '../hooks/useKeyboardShortcuts'
import EnvironmentBadge from '../components/shared/EnvironmentBadge'

export default function Login() {
  const [apiKey, setApiKey] = useState('')
  const [apiUrl, setApiUrl] = useState(getApiBaseUrl())
  const [error, setError] = useState('')
  const [showUrl, setShowUrl] = useState(false)
  const [loading, setLoading] = useState(false)
  const { login } = useAuth()
  const navigate = useNavigate()

  async function handleSubmit() {
    if (!apiKey.trim()) {
      setError('API key is required')
      return
    }

    setLoading(true)
    setError('')

    // Save custom URL if changed
    if (apiUrl && apiUrl !== import.meta.env.VITE_API_URL) {
      localStorage.setItem('admin_api_url', apiUrl)
    }

    try {
      await adminFetch('/api/v1/admin/diagnostics', {
        headers: {
          'Authorization': `Bearer ${apiKey}`,
        },
      })
      login(apiKey)
      navigate('/', { replace: true })
    } catch (err) {
      if (err instanceof ApiError) {
        if (err.status === 403) {
          setError('Invalid API key')
        } else {
          setError(`API error: ${err.message}`)
        }
      } else {
        setError('Cannot reach API. Check the URL.')
        setShowUrl(true)
      }
    } finally {
      setLoading(false)
    }
  }

  useKeyboardShortcuts({
    onSubmit: handleSubmit,
  })

  return (
    <div className="flex items-center justify-center min-h-screen bg-background">
      <div className="w-full max-w-sm">
        <div className="text-center mb-8">
          <h1 className="text-2xl font-bold text-primary mb-1">Palmera</h1>
          <p className="text-sm text-text-secondary">Safe TX Admin</p>
          <div className="mt-2">
            <EnvironmentBadge />
          </div>
        </div>

        <div className="bg-surface border border-primary/10 rounded-lg p-6">
          {showUrl && (
            <div className="mb-4">
              <label className="text-xs font-medium uppercase text-text-secondary mb-1.5 block">
                API URL
              </label>
              <input
                type="url"
                value={apiUrl}
                onChange={(e) => setApiUrl(e.target.value)}
                className="w-full bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text focus:outline-none focus:border-primary/30"
                placeholder="https://api.example.com"
              />
            </div>
          )}

          <div className="mb-4">
            <label className="text-xs font-medium uppercase text-text-secondary mb-1.5 block">
              Admin API Key
            </label>
            <input
              type="password"
              value={apiKey}
              onChange={(e) => {
                setApiKey(e.target.value)
                setError('')
              }}
              onKeyDown={(e) => {
                if (e.key === 'Enter') handleSubmit()
              }}
              className={`w-full bg-surface-alt border rounded-lg px-3 py-2 text-sm text-text font-mono focus:outline-none ${
                error
                  ? 'border-danger focus:border-danger'
                  : 'border-primary/10 focus:border-primary/30'
              }`}
              placeholder="Enter your API key"
              autoFocus
            />
            {error && (
              <p className="text-xs text-danger mt-1.5">{error}</p>
            )}
          </div>

          <button
            type="button"
            onClick={handleSubmit}
            disabled={loading}
            className="w-full bg-primary text-black rounded-lg px-4 py-2 text-sm font-semibold transition-colors hover:bg-primary/90 disabled:opacity-50 flex items-center justify-center gap-2"
          >
            {loading && <Loader2 className="w-4 h-4 animate-spin" />}
            Connect
          </button>
        </div>

        <p className="text-xs text-text-secondary text-center mt-4 font-mono truncate">
          {apiUrl || getApiBaseUrl() || window.location.origin}
        </p>
        <p className="text-xs text-text-secondary text-center mt-1">
          Press Ctrl+Enter to submit
        </p>
      </div>
    </div>
  )
}
