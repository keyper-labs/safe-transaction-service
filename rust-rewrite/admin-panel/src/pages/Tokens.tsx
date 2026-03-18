import TokenTable from '../components/tokens/TokenTable'
import { useTokens } from '../api/tokens'

export default function Tokens() {
  const { data } = useTokens({ limit: 1 })
  const totalCount = data?.count ?? 0

  return (
    <div>
      <div className="flex items-center justify-between mb-6">
        <h1 className="text-lg font-bold text-white">
          Tokens{totalCount > 0 ? ` (${totalCount.toLocaleString()})` : ''}
        </h1>
      </div>
      <TokenTable />
    </div>
  )
}
