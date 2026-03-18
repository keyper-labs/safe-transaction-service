import { useState, useEffect, useRef } from 'react'
import { useNavigate } from 'react-router-dom'
import { LayoutDashboard, FileCode, Coins, Cog, Info, Search, RefreshCw, Eye } from 'lucide-react'
import { ETH_ADDRESS_REGEX } from '../shared/AddressInput'
import { useSafeLookup } from '../../api/safeLookup'
import { formatNumber } from '../../lib/utils'

type Command = {
  path: string
  label: string
  icon: typeof LayoutDashboard
  group: 'page' | 'action'
}

const commands: Command[] = [
  { path: '/', label: 'Dashboard', icon: LayoutDashboard, group: 'page' },
  { path: '/contracts', label: 'Contracts', icon: FileCode, group: 'page' },
  { path: '/tokens', label: 'Tokens', icon: Coins, group: 'page' },
  { path: '/jobs', label: 'Jobs', icon: Cog, group: 'page' },
  { path: '/safe', label: 'Safe Lookup', icon: Search, group: 'page' },
  { path: '/system', label: 'System Info', icon: Info, group: 'page' },
  { path: '/jobs?reindex=SafeEvents', label: 'Reindex Safe Events', icon: RefreshCw, group: 'action' },
  { path: '/jobs?reindex=ERC20', label: 'Reindex ERC20', icon: RefreshCw, group: 'action' },
]

interface CommandPaletteProps {
  open: boolean
  onClose: () => void
}

function AddressPreview({ address }: { address: string }) {
  const { data, isLoading } = useSafeLookup(address)
  const navigate = useNavigate()

  if (isLoading) {
    return (
      <div className="px-4 py-3 border-t border-primary/10">
        <div className="h-4 w-48 bg-surface-alt rounded animate-pulse" />
      </div>
    )
  }

  if (!data) {
    return (
      <div className="px-4 py-3 border-t border-primary/10 text-xs text-text-secondary">
        No Safe found at this address
      </div>
    )
  }

  return (
    <div className="border-t border-primary/10 px-4 py-3">
      <div className="flex items-center justify-between mb-1">
        <span className="text-xs text-text-secondary uppercase">Safe Found</span>
        <button
          type="button"
          onClick={() => navigate(`/safe?address=${address}`)}
          className="text-xs text-primary hover:underline flex items-center gap-1"
        >
          <Eye className="w-3 h-3" />
          View details
        </button>
      </div>
      <div className="flex gap-4 text-xs text-text-secondary mt-1">
        {data.status && (
          <>
            <span>Nonce: <span className="text-text font-mono">{data.status.nonce}</span></span>
            <span>Threshold: <span className="text-text">{data.status.threshold}/{data.status.owners.length}</span></span>
            <span>Owners: <span className="text-text">{data.status.owners.length}</span></span>
          </>
        )}
        {data.activity && (
          <span>Txs: <span className="text-text">{formatNumber(data.activity.multisigTransactionCount)}</span></span>
        )}
      </div>
    </div>
  )
}

export default function CommandPalette({ open, onClose }: CommandPaletteProps) {
  const [query, setQuery] = useState('')
  const [selectedIndex, setSelectedIndex] = useState(0)
  const inputRef = useRef<HTMLInputElement>(null)
  const navigate = useNavigate()

  const isAddress = ETH_ADDRESS_REGEX.test(query.trim())

  const filtered = commands.filter((c) =>
    c.label.toLowerCase().includes(query.toLowerCase()),
  )

  const pages = filtered.filter((c) => c.group === 'page')
  const actions = filtered.filter((c) => c.group === 'action')
  const allItems = [...pages, ...actions]

  useEffect(() => {
    if (open) {
      setQuery('')
      setSelectedIndex(0)
      setTimeout(() => inputRef.current?.focus(), 50)
    }
  }, [open])

  useEffect(() => {
    setSelectedIndex(0)
  }, [query])

  function handleKeyDown(e: React.KeyboardEvent) {
    if (e.key === 'ArrowDown') {
      e.preventDefault()
      setSelectedIndex((i) => Math.min(i + 1, allItems.length - 1))
    } else if (e.key === 'ArrowUp') {
      e.preventDefault()
      setSelectedIndex((i) => Math.max(i - 1, 0))
    } else if (e.key === 'Enter') {
      if (isAddress) {
        navigate(`/safe?address=${query.trim()}`)
        onClose()
      } else if (allItems[selectedIndex]) {
        navigate(allItems[selectedIndex].path)
        onClose()
      }
    }
  }

  if (!open) return null

  return (
    <div className="fixed inset-0 z-50 flex items-start justify-center pt-[20vh]">
      <div className="fixed inset-0 bg-black/60" onClick={onClose} />
      <div className="relative bg-surface border border-primary/10 rounded-lg w-full max-w-md shadow-lg z-10 overflow-hidden">
        <div className="flex items-center gap-2 px-4 py-3 border-b border-primary/10">
          <Search className="w-4 h-4 text-text-secondary" />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={handleKeyDown}
            placeholder="Search pages, actions, or paste an address..."
            className="flex-1 bg-transparent text-sm text-text placeholder:text-text-secondary focus:outline-none"
          />
          <kbd className="text-xs text-text-secondary bg-surface-alt px-1.5 py-0.5 rounded">
            esc
          </kbd>
        </div>

        {isAddress ? (
          <AddressPreview address={query.trim()} />
        ) : (
          <div className="py-1 max-h-64 overflow-y-auto">
            {pages.length > 0 && (
              <>
                <p className="px-4 py-1.5 text-xs text-text-secondary uppercase">Pages</p>
                {pages.map((cmd) => {
                  const globalIdx = allItems.indexOf(cmd)
                  return (
                    <button
                      key={cmd.path}
                      type="button"
                      onClick={() => {
                        navigate(cmd.path)
                        onClose()
                      }}
                      className={`w-full flex items-center gap-3 px-4 py-2.5 text-sm transition-colors ${
                        globalIdx === selectedIndex
                          ? 'bg-primary/10 text-primary'
                          : 'text-text-secondary hover:text-text'
                      }`}
                    >
                      <cmd.icon className="w-4 h-4" />
                      {cmd.label}
                    </button>
                  )
                })}
              </>
            )}
            {actions.length > 0 && (
              <>
                <p className="px-4 py-1.5 text-xs text-text-secondary uppercase mt-1">Actions</p>
                {actions.map((cmd) => {
                  const globalIdx = allItems.indexOf(cmd)
                  return (
                    <button
                      key={cmd.path}
                      type="button"
                      onClick={() => {
                        navigate(cmd.path)
                        onClose()
                      }}
                      className={`w-full flex items-center gap-3 px-4 py-2.5 text-sm transition-colors ${
                        globalIdx === selectedIndex
                          ? 'bg-primary/10 text-primary'
                          : 'text-text-secondary hover:text-text'
                      }`}
                    >
                      <cmd.icon className="w-4 h-4" />
                      {cmd.label}
                    </button>
                  )
                })}
              </>
            )}
            {allItems.length === 0 && !isAddress && (
              <p className="px-4 py-3 text-sm text-text-secondary text-center">
                No results
              </p>
            )}
          </div>
        )}
      </div>
    </div>
  )
}
