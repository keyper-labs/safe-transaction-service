import { useState } from 'react'
import { Plus } from 'lucide-react'
import TokenTable from '../components/tokens/TokenTable'
import TokenDialog from '../components/tokens/TokenDialog'
import { useTokens } from '../api/tokens'

export default function Tokens() {
  const { data } = useTokens({ limit: 1 })
  const totalCount = data?.count ?? 0
  const [dialogOpen, setDialogOpen] = useState(false)

  return (
    <div>
      <div className="flex items-center justify-between mb-6">
        <h1 className="text-lg font-bold text-white">
          Tokens{totalCount > 0 ? ` (${totalCount.toLocaleString()})` : ''}
        </h1>
        <button
          type="button"
          onClick={() => setDialogOpen(true)}
          className="bg-primary text-black rounded-lg px-4 py-2 text-sm font-semibold transition-colors hover:bg-primary/90 flex items-center gap-1.5"
        >
          <Plus className="w-4 h-4" />
          Add Token
        </button>
      </div>
      <TokenTable />
      <TokenDialog open={dialogOpen} onClose={() => setDialogOpen(false)} />
    </div>
  )
}
