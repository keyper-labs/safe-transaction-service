import { useJobs } from '../../api/jobs'
import { formatNumber } from '../../lib/utils'
import { getStatusColor, statusBadge } from '../../lib/indexerStatus'
import ErrorState from '../shared/ErrorState'

export default function IndexingStatus() {
  const { data, error, refetch, isLoading } = useJobs(10_000)

  if (error) {
    return <ErrorState error={error} onRetry={() => { void refetch() }} />
  }

  return (
    <div>
      <div className="flex items-center justify-between mb-3">
        <h2 className="text-sm font-bold text-text">Indexing Status</h2>
        <span className="text-xs text-text-secondary">auto-refresh: 10s</span>
      </div>

      <div className="bg-surface rounded-lg border border-primary/10 overflow-hidden">
        <table className="w-full">
          <thead>
            <tr className="bg-surface-alt">
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Indexer</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Block</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-left">Status</th>
              <th className="text-xs uppercase text-text-secondary font-medium px-4 py-2 text-right">Behind</th>
            </tr>
          </thead>
          <tbody>
            {isLoading ? (
              Array.from({ length: 3 }).map((_, i) => (
                <tr key={i}>
                  <td className="px-4 py-3 border-t border-primary/10"><div className="h-4 w-24 bg-surface-alt rounded animate-pulse" /></td>
                  <td className="px-4 py-3 border-t border-primary/10"><div className="h-4 w-20 bg-surface-alt rounded animate-pulse" /></td>
                  <td className="px-4 py-3 border-t border-primary/10"><div className="h-4 w-16 bg-surface-alt rounded animate-pulse" /></td>
                  <td className="px-4 py-3 border-t border-primary/10"><div className="h-4 w-12 bg-surface-alt rounded animate-pulse ml-auto" /></td>
                </tr>
              ))
            ) : data?.indexers.map((indexer) => {
              const badge = statusBadge(indexer.status)
              return (
                <tr key={indexer.name} className="hover:bg-primary/5 transition-colors">
                  <td className="px-4 py-3 text-sm border-t border-primary/10">{indexer.name}</td>
                  <td className="px-4 py-3 text-sm font-mono border-t border-primary/10">{formatNumber(indexer.currentBlock)}</td>
                  <td className="px-4 py-3 border-t border-primary/10">
                    <span className={`inline-flex items-center rounded px-2 py-0.5 text-xs font-medium ${badge.bg}`}>
                      {badge.label}
                    </span>
                  </td>
                  <td className={`px-4 py-3 text-sm font-mono text-right border-t border-primary/10 ${getStatusColor(indexer.behind)}`}>
                    {formatNumber(indexer.behind)}
                  </td>
                </tr>
              )
            })}
          </tbody>
        </table>
      </div>
    </div>
  )
}
