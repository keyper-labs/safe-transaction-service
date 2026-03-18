import { useCallback, useSyncExternalStore } from 'react'
import { getChainId } from '../api/client'

function getStorageKey(): string {
  return `admin_api_key_${getChainId()}`
}

function getSnapshot(): boolean {
  return localStorage.getItem(getStorageKey()) !== null
}

function subscribe(callback: () => void): () => void {
  window.addEventListener('storage', callback)
  return () => window.removeEventListener('storage', callback)
}

export function useAuth() {
  const isAuthenticated = useSyncExternalStore(subscribe, getSnapshot)

  const login = useCallback((key: string) => {
    localStorage.setItem(getStorageKey(), key)
    window.dispatchEvent(new Event('storage'))
  }, [])

  const logout = useCallback(() => {
    localStorage.removeItem(getStorageKey())
    window.dispatchEvent(new Event('storage'))
  }, [])

  const getKey = useCallback((): string | null => {
    return localStorage.getItem(getStorageKey())
  }, [])

  return { isAuthenticated, login, logout, getKey }
}
