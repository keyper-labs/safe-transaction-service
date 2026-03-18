import { useState } from 'react'
import { X } from 'lucide-react'
import { useCreateToken } from '../../api/tokens'
import AddressInput, { ETH_ADDRESS_REGEX } from '../shared/AddressInput'

interface TokenDialogProps {
  open: boolean
  onClose: () => void
}

export default function TokenDialog({ open, onClose }: TokenDialogProps) {
  const createToken = useCreateToken()
  const [address, setAddress] = useState('')
  const [name, setName] = useState('')
  const [symbol, setSymbol] = useState('')
  const [decimals, setDecimals] = useState('18')
  const [logoUri, setLogoUri] = useState('')
  const [trusted, setTrusted] = useState(false)
  const [error, setError] = useState('')

  if (!open) return null

  function reset() {
    setAddress('')
    setName('')
    setSymbol('')
    setDecimals('18')
    setLogoUri('')
    setTrusted(false)
    setError('')
  }

  function handleClose() {
    reset()
    onClose()
  }

  async function handleSubmit(e: React.FormEvent) {
    e.preventDefault()
    setError('')

    if (!ETH_ADDRESS_REGEX.test(address)) {
      setError('Invalid Ethereum address')
      return
    }
    if (!name.trim()) {
      setError('Name is required')
      return
    }
    if (!symbol.trim()) {
      setError('Symbol is required')
      return
    }

    try {
      await createToken.mutateAsync({
        address,
        name: name.trim(),
        symbol: symbol.trim(),
        decimals: decimals ? parseInt(decimals, 10) : undefined,
        logoUri: logoUri.trim() || undefined,
        trusted,
      })
      handleClose()
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Failed to create token')
    }
  }

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/60" onClick={handleClose}>
      <div
        className="bg-surface border border-primary/10 rounded-xl w-full max-w-md p-6 shadow-lg"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between mb-4">
          <h2 className="text-lg font-bold text-text">Add Token</h2>
          <button type="button" onClick={handleClose} className="text-text-secondary hover:text-text">
            <X className="w-4 h-4" />
          </button>
        </div>

        <form onSubmit={handleSubmit} className="space-y-4">
          <div>
            <label className="block text-xs uppercase text-text-secondary font-medium mb-1">Address *</label>
            <AddressInput value={address} onChange={setAddress} />
          </div>

          <div className="grid grid-cols-2 gap-3">
            <div>
              <label className="block text-xs uppercase text-text-secondary font-medium mb-1">Name *</label>
              <input
                value={name}
                onChange={(e) => setName(e.target.value)}
                placeholder="USD Coin"
                className="w-full bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text focus:outline-none focus:border-primary/30"
              />
            </div>
            <div>
              <label className="block text-xs uppercase text-text-secondary font-medium mb-1">Symbol *</label>
              <input
                value={symbol}
                onChange={(e) => setSymbol(e.target.value)}
                placeholder="USDC"
                className="w-full bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text focus:outline-none focus:border-primary/30"
              />
            </div>
          </div>

          <div className="grid grid-cols-2 gap-3">
            <div>
              <label className="block text-xs uppercase text-text-secondary font-medium mb-1">Decimals</label>
              <input
                type="number"
                min="0"
                max="18"
                value={decimals}
                onChange={(e) => setDecimals(e.target.value)}
                className="w-full bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text font-mono focus:outline-none focus:border-primary/30"
              />
            </div>
            <div className="flex items-end pb-1">
              <label className="flex items-center gap-2 text-sm text-text-secondary cursor-pointer">
                <input
                  type="checkbox"
                  checked={trusted}
                  onChange={(e) => setTrusted(e.target.checked)}
                  className="rounded accent-primary"
                />
                Trusted
              </label>
            </div>
          </div>

          <div>
            <label className="block text-xs uppercase text-text-secondary font-medium mb-1">Logo URI</label>
            <input
              value={logoUri}
              onChange={(e) => setLogoUri(e.target.value)}
              placeholder="https://..."
              className="w-full bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text focus:outline-none focus:border-primary/30"
            />
          </div>

          {error && (
            <p className="text-xs text-danger">{error}</p>
          )}

          <div className="flex items-center justify-end gap-3 pt-2">
            <button
              type="button"
              onClick={handleClose}
              className="bg-surface border border-primary/20 text-text-secondary rounded-lg px-4 py-2 text-sm transition-colors hover:text-text"
            >
              Cancel
            </button>
            <button
              type="submit"
              disabled={createToken.isPending}
              className="bg-primary text-black rounded-lg px-4 py-2 text-sm font-semibold transition-colors hover:bg-primary/90 disabled:opacity-40"
            >
              {createToken.isPending ? 'Adding...' : 'Add Token'}
            </button>
          </div>
        </form>
      </div>
    </div>
  )
}
