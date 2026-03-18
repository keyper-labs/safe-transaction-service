import { useState } from 'react'
import { useUpdateToken } from '../../api/tokens'

interface TokenBulkActionsProps {
  selectedAddresses: string[]
  onComplete: () => void
}

export default function TokenBulkActions({ selectedAddresses, onComplete }: TokenBulkActionsProps) {
  const updateMutation = useUpdateToken()
  const [loading, setLoading] = useState<string | null>(null)

  if (selectedAddresses.length === 0) return null

  async function bulkUpdate(payload: { trusted?: boolean; spam?: boolean }) {
    const action = payload.trusted ? 'trust' : payload.spam ? 'spam' : 'clear'
    setLoading(action)
    try {
      for (const address of selectedAddresses) {
        await updateMutation.mutateAsync({ address, ...payload })
      }
      onComplete()
    } finally {
      setLoading(null)
    }
  }

  return (
    <div className="flex items-center gap-3 py-3 px-4 bg-surface-alt border border-primary/10 rounded-lg">
      <span className="text-sm text-text-secondary">
        Selected: <span className="text-text font-medium">{selectedAddresses.length}</span>
      </span>
      <div className="flex gap-2 ml-auto">
        <button
          type="button"
          disabled={!!loading}
          onClick={() => bulkUpdate({ trusted: true, spam: false })}
          className="bg-surface border border-primary/20 text-text-secondary rounded-lg px-3 py-1.5 text-sm transition-colors hover:text-text disabled:opacity-50"
        >
          {loading === 'trust' ? 'Updating...' : 'Mark Trusted'}
        </button>
        <button
          type="button"
          disabled={!!loading}
          onClick={() => bulkUpdate({ spam: true, trusted: false })}
          className="bg-surface border border-danger/20 text-danger rounded-lg px-3 py-1.5 text-sm transition-colors hover:text-danger disabled:opacity-50"
        >
          {loading === 'spam' ? 'Updating...' : 'Mark Spam'}
        </button>
        <button
          type="button"
          disabled={!!loading}
          onClick={() => bulkUpdate({ trusted: false, spam: false })}
          className="bg-surface border border-primary/20 text-text-secondary rounded-lg px-3 py-1.5 text-sm transition-colors hover:text-text disabled:opacity-50"
        >
          {loading === 'clear' ? 'Updating...' : 'Clear Flags'}
        </button>
      </div>
    </div>
  )
}
