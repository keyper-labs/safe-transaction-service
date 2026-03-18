import { useState, useEffect, useRef } from 'react'
import { useNavigate } from 'react-router-dom'
import { LayoutDashboard, FileCode, Coins, Cog, Info, Search } from 'lucide-react'

const pages = [
  { path: '/', label: 'Dashboard', icon: LayoutDashboard },
  { path: '/contracts', label: 'Contracts', icon: FileCode },
  { path: '/tokens', label: 'Tokens', icon: Coins },
  { path: '/jobs', label: 'Jobs', icon: Cog },
  { path: '/system', label: 'System Info', icon: Info },
]

interface CommandPaletteProps {
  open: boolean
  onClose: () => void
}

export default function CommandPalette({ open, onClose }: CommandPaletteProps) {
  const [query, setQuery] = useState('')
  const [selectedIndex, setSelectedIndex] = useState(0)
  const inputRef = useRef<HTMLInputElement>(null)
  const navigate = useNavigate()

  const filtered = pages.filter((p) =>
    p.label.toLowerCase().includes(query.toLowerCase()),
  )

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
      setSelectedIndex((i) => Math.min(i + 1, filtered.length - 1))
    } else if (e.key === 'ArrowUp') {
      e.preventDefault()
      setSelectedIndex((i) => Math.max(i - 1, 0))
    } else if (e.key === 'Enter' && filtered[selectedIndex]) {
      navigate(filtered[selectedIndex].path)
      onClose()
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
            placeholder="Go to page..."
            className="flex-1 bg-transparent text-sm text-text placeholder:text-text-secondary focus:outline-none"
          />
          <kbd className="text-xs text-text-secondary bg-surface-alt px-1.5 py-0.5 rounded">
            esc
          </kbd>
        </div>

        <ul className="py-1 max-h-64 overflow-y-auto">
          {filtered.map((page, i) => (
            <li key={page.path}>
              <button
                type="button"
                onClick={() => {
                  navigate(page.path)
                  onClose()
                }}
                className={`w-full flex items-center gap-3 px-4 py-2.5 text-sm transition-colors ${
                  i === selectedIndex
                    ? 'bg-primary/10 text-primary'
                    : 'text-text-secondary hover:text-text'
                }`}
              >
                <page.icon className="w-4 h-4" />
                {page.label}
              </button>
            </li>
          ))}
          {filtered.length === 0 && (
            <li className="px-4 py-3 text-sm text-text-secondary text-center">
              No results
            </li>
          )}
        </ul>
      </div>
    </div>
  )
}
