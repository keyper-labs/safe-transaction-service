import { Lock } from 'lucide-react'
import { getChainId } from '../../api/client'
import { useAuth } from '../../hooks/useAuth'
import EnvironmentBadge from '../shared/EnvironmentBadge'

export default function Header() {
  const { logout } = useAuth()
  const chainId = getChainId()

  return (
    <header className="h-12 bg-surface border-b border-primary/10 flex items-center justify-between px-4 shrink-0">
      <div className="flex items-center gap-3">
        <span className="text-sm font-bold text-primary">Palmera</span>
        <span className="text-sm font-medium text-text">Safe TX Admin</span>
        <span className="bg-primary/10 text-primary text-xs rounded px-2 py-0.5">
          Chain {chainId}
        </span>
        <EnvironmentBadge />
      </div>

      <button
        type="button"
        onClick={logout}
        title="Logout"
        className="text-text-secondary hover:text-text transition-colors p-1.5"
      >
        <Lock className="w-4 h-4" />
      </button>
    </header>
  )
}
