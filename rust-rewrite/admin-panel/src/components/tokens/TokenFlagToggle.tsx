import { useState } from 'react'
import { Loader2 } from 'lucide-react'
import { useUpdateToken } from '../../api/tokens'

interface TokenFlagToggleProps {
  address: string
  field: 'trusted' | 'spam'
  value: boolean
}

export default function TokenFlagToggle({ address, field, value }: TokenFlagToggleProps) {
  const updateMutation = useUpdateToken()
  const [optimistic, setOptimistic] = useState(value)
  const [loading, setLoading] = useState(false)

  async function handleToggle() {
    const newValue = !optimistic
    setOptimistic(newValue)
    setLoading(true)
    try {
      await updateMutation.mutateAsync({
        address,
        [field]: newValue,
      })
    } catch {
      setOptimistic(!newValue)
    } finally {
      setLoading(false)
    }
  }

  if (loading) {
    return <Loader2 className="w-3.5 h-3.5 text-text-secondary animate-spin mx-auto" />
  }

  return (
    <button
      type="button"
      onClick={handleToggle}
      className="flex items-center justify-center w-full cursor-pointer"
      title={`${optimistic ? 'Remove' : 'Set'} ${field}`}
    >
      {optimistic ? (
        <span
          className={`inline-block w-2 h-2 rounded-full ${
            field === 'trusted' ? 'bg-primary' : 'bg-danger'
          }`}
        />
      ) : (
        <span className="text-text-secondary text-xs">-</span>
      )}
    </button>
  )
}
