import { useState } from 'react'
import { useReindexSafeEvents, useReindexErc20 } from '../../api/jobs'
import { addOperation } from './OperationLog'

interface ReindexRowProps {
  label: string
  onSubmit: (block: number) => void
  isPending: boolean
}

function ReindexRow({ label, onSubmit, isPending }: ReindexRowProps) {
  const [value, setValue] = useState('')

  function handleSubmit(e: React.FormEvent) {
    e.preventDefault()
    const block = parseInt(value, 10)
    if (isNaN(block) || block < 0) return
    onSubmit(block)
  }

  return (
    <form onSubmit={handleSubmit} className="flex items-center gap-3">
      <label className="text-sm text-text-secondary w-44 shrink-0">{label} from block:</label>
      <input
        type="number"
        min="0"
        value={value}
        onChange={(e) => setValue(e.target.value)}
        placeholder="0"
        className="bg-surface-alt border border-primary/10 rounded-lg px-3 py-2 text-sm text-text font-mono w-36 focus:outline-none focus:border-primary/30"
      />
      <button
        type="submit"
        disabled={isPending || value === ''}
        className="bg-surface border border-primary/20 text-text-secondary rounded-lg px-4 py-2 text-sm transition-colors hover:text-text disabled:opacity-40 disabled:cursor-not-allowed"
      >
        {isPending ? 'Reindexing...' : 'Reindex'}
      </button>
    </form>
  )
}

export default function ReindexForm() {
  const safeEvents = useReindexSafeEvents()
  const erc20 = useReindexErc20()

  function handleSafeEvents(fromBlock: number) {
    safeEvents.mutate(fromBlock, {
      onSuccess: (data) => {
        addOperation(`Reindex SafeEvents from block ${fromBlock}`, 'OK', data.detail)
      },
      onError: (err) => {
        addOperation(`Reindex SafeEvents from block ${fromBlock}`, 'Error', err.message)
      },
    })
  }

  function handleErc20(fromBlock: number) {
    erc20.mutate(fromBlock, {
      onSuccess: (data) => {
        addOperation(`Reindex ERC20 from block ${fromBlock}`, 'OK', data.detail)
      },
      onError: (err) => {
        addOperation(`Reindex ERC20 from block ${fromBlock}`, 'Error', err.message)
      },
    })
  }

  return (
    <div>
      <h2 className="text-sm font-bold text-text mb-3">Reindex</h2>
      <div className="space-y-3">
        <ReindexRow label="SafeEvents" onSubmit={handleSafeEvents} isPending={safeEvents.isPending} />
        <ReindexRow label="ERC20" onSubmit={handleErc20} isPending={erc20.isPending} />
      </div>
    </div>
  )
}
